//! 局域网发送(D39):PC = axum ws 服务端,手机 ToLive「扫码连接」页连入后,
//! 把导出成品(同名 JPEG+MP4 对)顺序推给手机,由手机写进相册 DCIM/ToLive/动图,
//! vivo 相册同名配对即实况 —— 消除"导出后用线拷到手机"的二次操作。
//!
//! 协议(JSON 文本帧 + 二进制载荷,单文件流):
//! C→S hello{token,device} → S→C welcome{pc}
//! S→C send-start{job,files:[{id,name,kind,size}]} → C→S ready
//! S→C 二进制块(512KB,顺序与清单一致:每对先 jpg 后 mp4)
//! 每对收齐 → C→S pair-done{status:"saved"|"skip"|"err"}
//! 全部完成 → S→C send-done{ok,skip,failed}
//! PC 收到 pair-done 才发下一对:进度节拍与手机落库节拍一致,天然限速。

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;
use tokio::sync::{mpsc, Mutex, Notify};

/// 发给前端的事件(命令层转发为 Tauri "lan-event")
#[derive(Clone, Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct LanEvent {
    /// phone = 手机连接状态变化 / send-progress = 发送进度 / send-done = 任务结束
    kind: String,
    connected: bool,
    device: String,
    done: usize,
    total: usize,
    filename: String,
    ok: usize,
    skip: usize,
    failed: Vec<String>,
}

impl LanEvent {
    fn phone(connected: bool, device: &str) -> Self {
        Self { kind: "phone".into(), connected, device: device.into(), ..Default::default() }
    }
    fn progress(done: usize, total: usize, filename: &str) -> Self {
        Self { kind: "send-progress".into(), done, total, filename: filename.into(), ..Default::default() }
    }
    fn done(ok: usize, skip: usize, failed: Vec<String>) -> Self {
        Self { kind: "send-done".into(), ok, skip, failed, ..Default::default() }
    }
}

pub type EventSink = Arc<dyn Fn(LanEvent) + Send + Sync>;

struct Conn {
    device: String,
    sink: futures_util::stream::SplitSink<WebSocket, Message>,
    ack_rx: mpsc::UnboundedReceiver<String>,
    /// 被新连接挤掉时唤醒本连接的读循环
    kicked: Arc<Notify>,
}

pub struct LanHub {
    token: Mutex<String>,
    conn: Mutex<Option<Conn>>,
    event: EventSink,
}

impl LanHub {
    pub fn new(token: String, event: EventSink) -> Arc<Self> {
        Arc::new(Self { token: Mutex::new(token), conn: Mutex::new(None), event })
    }

    fn emit(&self, ev: LanEvent) {
        self.event.clone()(ev);
    }

    /// 换配对码(重置配对):已建立的会话不主动断,重连才需新码
    pub async fn update_token(&self, token: String) {
        *self.token.lock().await = token;
    }

    /// 同步快照(try_lock:锁被发送任务占着 = 正在发送 = 视为已连接)
    pub fn connected(&self) -> (bool, String) {
        match self.conn.try_lock() {
            Ok(g) => match &*g {
                None => (false, String::new()),
                Some(c) => (true, c.device.clone()),
            },
            Err(_) => (true, "手机".into()),
        }
    }

    /// 常驻监听;调用方 spawn,返回错误仅记日志
    pub async fn serve(self: Arc<Self>, port: u16) -> Result<(), String> {
        let listener = tokio::net::TcpListener::bind(("0.0.0.0", port))
            .await
            .map_err(|e| format!("端口 {port} 监听失败:{e}"))?;
        self.serve_listener(listener).await
    }

    async fn serve_listener(self: Arc<Self>, listener: tokio::net::TcpListener) -> Result<(), String> {
        let router = Router::new().route("/ws", get(ws_upgrade)).with_state(self);
        axum::serve(listener, router).await.map_err(|e| format!("ws 服务异常:{e}"))
    }
}

async fn ws_upgrade(ws: WebSocketUpgrade, State(hub): State<Arc<LanHub>>) -> Response {
    ws.on_upgrade(move |socket| handle_socket(socket, hub))
}

#[derive(Deserialize)]
struct Hello {
    #[serde(rename = "type")]
    _kind: String,
    #[serde(default)]
    token: String,
    #[serde(default)]
    device: String,
}

async fn handle_socket(socket: WebSocket, hub: Arc<LanHub>) {
    let (mut sink, mut stream) = socket.split();
    // 门禁:10s 内第一帧必须是带 token 的 hello,不对就断
    let token_now = hub.token.lock().await.clone();
    let device = match tokio::time::timeout(Duration::from_secs(10), stream.next()).await {
        Ok(Some(Ok(Message::Text(t)))) => match serde_json::from_str::<Hello>(t.as_str()) {
            Ok(h) if h.token == token_now => {
                if h.device.is_empty() { "手机".to_string() } else { h.device }
            }
            _ => {
                let _ = sink
                    .send(Message::Text(r#"{"type":"error","msg":"配对码不匹配"}"#.to_string().into()))
                    .await;
                let _ = sink.close().await;
                return;
            }
        },
        _ => {
            let _ = sink.close().await;
            return;
        }
    };

    let kicked = Arc::new(Notify::new());
    let (ack_tx, ack_rx) = mpsc::unbounded_channel::<String>();
    {
        let mut g = hub.conn.lock().await;
        // 单会话:挤掉旧会话(礼貌关闭 + 唤醒其读循环)
        if let Some(mut old) = g.take() {
            let _ = old
                .sink
                .send(Message::Text(r#"{"type":"kicked"}"#.to_string().into()))
                .await;
            let _ = old.sink.close().await;
            old.kicked.notify_waiters();
        }
        *g = Some(Conn { device: device.clone(), sink, ack_rx, kicked: kicked.clone() });
        if let Some(c) = g.as_mut() {
            let _ = c
                .sink
                .send(Message::Text(r#"{"type":"welcome","pc":"ToLive"}"#.to_string().into()))
                .await;
        }
    }
    hub.emit(LanEvent::phone(true, &device));

    // 读循环:控制帧转投发送任务;断开/被挤则清状态
    loop {
        let msg = tokio::select! {
            m = stream.next() => match m {
                Some(Ok(m)) => m,
                _ => break,
            },
            _ = kicked.notified() => break,
        };
        match msg {
            Message::Text(t) => {
                let _ = ack_tx.send(t.to_string());
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    let mut g = hub.conn.lock().await;
    // 只在仍是当前连接时清状态(被挤掉的老连接退出时不误伤新连接)
    if matches!(&*g, Some(c) if Arc::ptr_eq(&c.kicked, &kicked)) {
        *g = None;
        drop(g);
        hub.emit(LanEvent::phone(false, &device));
    }
}

// ---------- 发送任务 ----------

#[derive(Serialize, Clone)]
pub struct SendFile {
    id: String,
    name: String,
    kind: String,
    size: u64,
}

/// 待发送的一对成品(桌面导出:jpg 为封面,同名 mp4 为切窗)
pub struct SendPair {
    pub src_name: String,
    pub jpg: PathBuf,
    pub mp4: PathBuf,
}

#[derive(Serialize, Default, Clone, Debug)]
pub struct SendOutcome {
    ok: usize,
    skip: usize,
    failed: Vec<String>,
}

const CHUNK: usize = 512 * 1024;

/// 把成品对顺序推给当前连接的手机。持锁贯穿任务:发送期间不会出现第二个
/// 发送方;手机掉线即终止任务并清连接(前端收到 phone:false 事件)。
pub async fn send_pairs(hub: &Arc<LanHub>, pairs: Vec<SendPair>) -> Result<SendOutcome, String> {
    // 清单装配:缺文件的对直接进 failed,不进协议
    let mut files: Vec<SendFile> = Vec::new();
    let mut plan: Vec<(PathBuf, PathBuf, String)> = Vec::new(); // (jpg, mp4, 展示名 = jpg stem)
    let mut outcome = SendOutcome::default();
    for p in &pairs {
        let jm = std::fs::metadata(&p.jpg).ok();
        let mm = std::fs::metadata(&p.mp4).ok();
        match (jm, mm, p.jpg.file_name(), p.mp4.file_name()) {
            (Some(a), Some(b), Some(jn), Some(mn)) => {
                let stem = p
                    .jpg
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| jn.to_string_lossy().into_owned());
                let i = files.len();
                files.push(SendFile {
                    id: format!("f{i}"),
                    name: jn.to_string_lossy().into_owned(),
                    kind: "jpg".into(),
                    size: a.len(),
                });
                files.push(SendFile {
                    id: format!("f{}", i + 1),
                    name: mn.to_string_lossy().into_owned(),
                    kind: "mp4".into(),
                    size: b.len(),
                });
                plan.push((p.jpg.clone(), p.mp4.clone(), stem));
            }
            _ => outcome.failed.push(format!("{}:成品文件缺失", p.src_name)),
        }
    }
    if files.is_empty() {
        return Err("没有可发送的成品(文件可能已被移动或删除)".into());
    }

    let mut g = hub.conn.lock().await;
    if g.is_none() {
        return Err("手机未连接——先在手机 ToLive「扫码连接」页连上电脑".into());
    }
    // 清掉上个任务遗留的控制帧
    if let Some(c) = g.as_mut() {
        while let Ok(_) = c.ack_rx.try_recv() {}
    }

    let start = serde_json::json!({ "type": "send-start", "job": now_ms(), "files": files });
    if let Err(e) = conn_send(&mut g, Message::Text(start.to_string().into())).await {
        kill(&mut g, &hub.event);
        return Err(format!("手机连接已断开:{e}"));
    }
    if let Err(e) = conn_wait(&mut g, "ready", 15_000).await {
        return Err(e); // 手机在但不应答:保留连接,可重试
    }

    let total = plan.len();
    for (idx, (jpg, mp4, stem)) in plan.into_iter().enumerate() {
        hub.emit(LanEvent::progress(idx, total, &stem));
        for path in [&jpg, &mp4] {
            if let Err(e) = send_file(&mut g, path).await {
                kill(&mut g, &hub.event);
                return Err(format!("发送 {stem} 中断:{e}"));
            }
        }
        match conn_wait(&mut g, "pair-done", 60_000).await {
            Ok(status) => match status.as_str() {
                "saved" => outcome.ok += 1,
                "skip" => outcome.skip += 1,
                _ => outcome.failed.push(format!("{stem}:手机落库失败")),
            },
            Err(e) => {
                kill(&mut g, &hub.event);
                return Err(format!("发送 {stem} 中断:{e}"));
            }
        }
    }

    let done_msg = serde_json::json!({
        "type": "send-done", "ok": outcome.ok, "skip": outcome.skip, "failed": outcome.failed
    });
    if let Err(e) = conn_send(&mut g, Message::Text(done_msg.to_string().into())).await {
        kill(&mut g, &hub.event);
        return Err(format!("手机连接已断开:{e}"));
    }
    drop(g);
    hub.emit(LanEvent::done(outcome.ok, outcome.skip, outcome.failed.clone()));
    Ok(outcome)
}

fn kill(g: &mut Option<Conn>, ev: &EventSink) {
    *g = None;
    ev(LanEvent::phone(false, ""));
}

async fn conn_send(g: &mut Option<Conn>, msg: Message) -> Result<(), String> {
    match g.as_mut() {
        Some(c) => c.sink.send(msg).await.map_err(|e| e.to_string()),
        None => Err("手机未连接".into()),
    }
}

async fn conn_wait(g: &mut Option<Conn>, kind: &str, ms: u64) -> Result<String, String> {
    match g.as_mut() {
        Some(c) => wait_for(&mut c.ack_rx, kind, ms).await,
        None => Err("手机未连接".into()),
    }
}

/// 单个文件按 512KB 块推完(ws 走 TCP,块间背压由 socket 缓冲天然承接)
async fn send_file(g: &mut Option<Conn>, path: &Path) -> Result<(), String> {
    let mut f = tokio::fs::File::open(path).await.map_err(|e| format!("读 {path:?} 失败:{e}"))?;
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = f.read(&mut buf).await.map_err(|e| format!("读 {path:?} 失败:{e}"))?;
        if n == 0 {
            return Ok(());
        }
        conn_send(g, Message::Binary(buf[..n].to_vec().into())).await?;
    }
}

/// 等某类控制帧;期间收到其它类型忽略(未知帧不致命)
async fn wait_for(rx: &mut mpsc::UnboundedReceiver<String>, kind: &str, ms: u64) -> Result<String, String> {
    let dl = Duration::from_millis(ms);
    loop {
        let raw = tokio::time::timeout(dl, rx.recv())
            .await
            .map_err(|_| format!("等待手机应答 {kind} 超时"))?;
        let raw = raw.ok_or("手机连接已断开")?;
        let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null);
        if v.get("type").and_then(|x| x.as_str()) == Some(kind) {
            return Ok(v.get("status").and_then(|x| x.as_str()).unwrap_or("").to_string());
        }
    }
}

// ---------- QR / 网卡 ----------

/// 候选局域网 IPv4(默认路由出口排最前,去重,最多 4 个)。
/// 排除 VMware/VBox/Hyper-V/WSL/Docker/蓝牙/TAP 等虚拟/桥接网卡:这些地址手机
/// 路由不到,留在二维码候选里只会逐个 4s 超时拖慢扫码连接。
pub fn lan_ips() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if let Ok(ip) = local_ip_address::local_ip() {
        if is_lan_v4(ip) {
            out.push(ip.to_string());
        }
    }
    if let Ok(ifas) = local_ip_address::list_afinet_netifas() {
        for (name, ip) in ifas {
            let s = ip.to_string();
            if is_lan_v4(ip) && !is_virtual_iface(&name) && !out.contains(&s) {
                out.push(s);
            }
        }
    }
    out.truncate(4);
    out
}

/// 接口名是否为虚拟/桥接网卡(大小写不敏感关键词匹配)
fn is_virtual_iface(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "vmnet", "vbox", "virtualbox", "vethernet", "wsl", "hyper-v", "hyperv",
        "docker", "bluetooth", "loopback", "ppp", "tap", "tun", "veth",
    ]
    .iter()
    .any(|k| n.contains(k))
}

fn is_lan_v4(ip: IpAddr) -> bool {
    let IpAddr::V4(v) = ip else { return false };
    let o = v.octets();
    o[0] == 10 || (o[0] == 192 && o[1] == 168) || (o[0] == 172 && (16..=31).contains(&o[1]))
}

/// QR 载荷:手机逐个试连 ips,直到有一个通
pub fn qr_payload(token: &str, port: u16, ips: &[String]) -> String {
    format!("tolive://lan?token={token}&port={port}&ips={}", ips.join(","))
}

pub fn qr_svg(payload: &str) -> Result<String, String> {
    use qrcode::render::svg;
    let code = qrcode::QrCode::new(payload.as_bytes()).map_err(|e| e.to_string())?;
    Ok(code
        .render::<svg::Color>()
        .min_dimensions(260, 260)
        .dark_color(svg::Color("#111111"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_v4_filter() {
        assert!(is_lan_v4("192.168.1.5".parse().unwrap()));
        assert!(is_lan_v4("10.0.0.2".parse().unwrap()));
        assert!(is_lan_v4("172.20.1.1".parse().unwrap()));
        assert!(!is_lan_v4("8.8.8.8".parse().unwrap()));
        assert!(!is_lan_v4("127.0.0.1".parse().unwrap()));
        assert!(!is_lan_v4("::1".parse().unwrap()));
    }

    #[test]
    fn virtual_iface_filter() {
        assert!(is_virtual_iface("VMware Network Adapter VMnet8"));
        assert!(is_virtual_iface("vEthernet (WSL (Hyper-V firewall))"));
        assert!(is_virtual_iface("VirtualBox Host-Only Network"));
        assert!(is_virtual_iface("docker0"));
        assert!(is_virtual_iface("Bluetooth Network Connection"));
        assert!(!is_virtual_iface("以太网"));
        assert!(!is_virtual_iface("Wi-Fi"));
        assert!(!is_virtual_iface("dev03"));
    }

    #[test]
    fn qr_payload_carries_all() {
        let p = qr_payload("abc123", 47123, &["192.168.1.5".into(), "192.168.56.1".into()]);
        assert!(p.starts_with("tolive://lan?token=abc123&port=47123&ips=192.168.1.5,192.168.56.1"));
        let svg = qr_svg(&p).unwrap();
        assert!(svg.contains("<svg") && svg.len() > 500);
    }

    /// 端到端:模拟手机端走完 hello → send-start → 收字节 → pair-done → send-done
    #[tokio::test]
    async fn smoke_pair_transfer() {
        let tmp = std::env::temp_dir().join(format!("tolive_lan_test_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let jpg = tmp.join("a.jpg");
        let mp4 = tmp.join("a.mp4");
        std::fs::write(&jpg, vec![7u8; 300_000]).unwrap();
        std::fs::write(&mp4, vec![9u8; 100_000]).unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hub = LanHub::new("tok".into(), Arc::new(|_e| {}));
        tokio::spawn(hub.clone().serve_listener(listener));

        // 模拟手机端客户端
        let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap();
        let (mut sink, mut stream) = futures_util::StreamExt::split(ws);
        sink.send(tokio_tungstenite::tungstenite::Message::Text(
            serde_json::json!({"type":"hello","token":"tok","device":"测试机"}).to_string(),
        ))
        .await
        .unwrap();
        // welcome
        let first = stream.next().await.unwrap().unwrap();
        assert!(first.to_text().unwrap().contains("welcome"));

        let hub2 = hub.clone();
        let jpg2 = jpg.clone();
        let mp42 = mp4.clone();
        let send_task = tokio::spawn(async move {
            send_pairs(
                &hub2,
                vec![SendPair { src_name: "a".into(), jpg: jpg2, mp4: mp42 }],
            )
            .await
        });

        // send-start → ready
        loop {
            let msg = stream.next().await.unwrap().unwrap();
            let t = msg.to_text().unwrap().to_string();
            if t.contains("send-start") {
                assert!(t.contains("\"size\":300000"));
                break;
            }
        }
        sink.send(tokio_tungstenite::tungstenite::Message::Text(
            r#"{"type":"ready"}"#.to_string(),
        ))
        .await
        .unwrap();

        // 收齐 400000 字节(先 jpg 后 mp4)
        let mut total = 0usize;
        while total < 400_000 {
            let msg = stream.next().await.unwrap().unwrap();
            if let tokio_tungstenite::tungstenite::Message::Binary(b) = msg {
                total += b.len();
            }
        }
        assert_eq!(total, 400_000);
        sink.send(tokio_tungstenite::tungstenite::Message::Text(
            r#"{"type":"pair-done","status":"saved"}"#.to_string(),
        ))
        .await
        .unwrap();

        let out = send_task.await.unwrap().unwrap();
        assert_eq!(out.ok, 1);
        assert_eq!(out.skip, 0);
        // send-done 已由服务端发出
        let last = stream.next().await.unwrap().unwrap();
        assert!(last.to_text().unwrap().contains("send-done"));

        std::fs::remove_dir_all(&tmp).ok();
    }

    /// 错 token 必须被拒:连接收不到 welcome,直接被关
    #[tokio::test]
    async fn rejects_bad_token() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hub = LanHub::new("tok".into(), Arc::new(|_e| {}));
        tokio::spawn(hub.clone().serve_listener(listener));

        let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws")).await.unwrap();
        let (mut sink, mut stream) = futures_util::StreamExt::split(ws);
        sink.send(tokio_tungstenite::tungstenite::Message::Text(
            serde_json::json!({"type":"hello","token":"wrong","device":"x"}).to_string(),
        ))
        .await
        .unwrap();
        let msg = stream.next().await.unwrap().unwrap();
        assert!(msg.to_text().unwrap().contains("error"));
    }
}
