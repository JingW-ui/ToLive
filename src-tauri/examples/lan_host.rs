//! D39 集成验证宿主:用**真实的** lan.rs 服务端起监听,等手机连入后
//! 把一对成品(jpg+mp4)发过去,打印事件与结果 —— 手机端 e2e 不靠 mock 重写协议。
//! 用法:cargo run -p tolive-app --example lan_host -- <port> <token> <jpg> <mp4>

use std::sync::Arc;
use std::time::Duration;

use tolive_app_lib::lan::{send_pairs, LanEvent, LanHub, SendPair};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 4 {
        eprintln!("用法:lan_host <port> <token> <jpg> <mp4>");
        std::process::exit(1);
    }
    let port: u16 = args[0].parse().expect("端口");
    let token = args[1].clone();
    let jpg = args[2].clone();
    let mp4 = args[3].clone();

    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async move {
        let hub = LanHub::new(
            token,
            Arc::new(|e: LanEvent| println!("event {e:?}")),
        );
        let h2 = hub.clone();
        tokio::spawn(async move {
            if let Err(e) = h2.serve(port).await {
                eprintln!("serve 失败:{e}");
                std::process::exit(3);
            }
        });
        println!("listening on {port},等待手机连入…");
        let mut waited = 0u32;
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            waited += 500;
            let (c, dev) = hub.connected();
            if c {
                println!("手机已连入:{dev}");
                break;
            }
            if waited > 180_000 {
                eprintln!("超时:手机未连入");
                std::process::exit(2);
            }
        }
        tokio::time::sleep(Duration::from_millis(800)).await;
        let pairs = vec![SendPair { src_name: "lan_host".into(), jpg: jpg.into(), mp4: mp4.into() }];
        match send_pairs(&hub, pairs).await {
            Ok(o) => println!("发送结果 {o:?}"),
            Err(e) => {
                eprintln!("发送失败:{e}");
                std::process::exit(4);
            }
        }
    });
}
