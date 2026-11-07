//! 检查任意「疑似动态照片」文件的内部结构(真机兼容性排查的手术刀)。
//!
//! 用法:cargo run -p tolive-mp --example inspect_motion_photo -- <文件.jpg>
//!
//! 输出:JPEG 段布局、XMP 关键字段、按 EOF 回退语义换算的视频起点及其起始签名,
//! 用于和真机自产动态照片(如 vivo 相机样张)做字节级对照。

fn main() {
    let path = std::env::args().nth(1).expect("用法: inspect_motion_photo <文件>");
    let jpg = std::fs::read(&path).expect("读文件失败");
    println!("文件: {path}  ({} bytes)", jpg.len());
    if jpg.len() < 4 || jpg[0] != 0xFF || jpg[1] != 0xD8 {
        println!("⚠ 不是 JPEG(SOI 缺失)");
        return;
    }

    println!("--- JPEG 段结构 ---");
    let mut i = 2usize;
    let mut xmp: Option<(usize, usize)> = None;
    while i + 4 <= jpg.len() && jpg[i] == 0xFF && !matches!(jpg[i + 1], 0xD8 | 0x01 | 0xD0..=0xD7) {
        let marker = jpg[i + 1];
        if marker == 0xDA {
            println!("[{i:>10}] FFDA SOS(熵数据开始,其后 {} bytes)", jpg.len() - i);
            break;
        }
        let len = u16::from_be_bytes([jpg[i + 2], jpg[i + 3]]) as usize;
        let name = match marker {
            0xE0 => "APP0(JFIF)",
            0xE1 => "APP1",
            0xE2 => "APP2",
            0xDB => "DQT",
            0xDD => "DRI",
            0xC0 | 0xC2 => "SOF",
            0xC4 => "DHT",
            0xEE => "APP14",
            _ => "段",
        };
        let header = b"http://ns.adobe.com/xap/1.0/\0";
        let is_xmp = marker == 0xE1
            && len >= 2 + header.len()
            && &jpg[i + 4..i + 4 + header.len()] == header;
        println!("[{i:>10}] FF{marker:02X} {name} len={len}{}", if is_xmp { " (XMP)" } else { "" });
        if is_xmp {
            xmp = Some((i + 4 + header.len(), i + 2 + len));
        }
        i += 2 + len;
    }
    println!(
        "文件尾 2 字节 = {:02X?}(纯封面应为 [FF, D9];合成动态照片则是视频末字节)",
        &jpg[jpg.len() - 2..]
    );
    println!("尾 16 字节: {:02X?}", &jpg[jpg.len() - 16..]);

    let Some((s, e)) = xmp else {
        println!("⚠ 未找到 XMP APP1 —— 这本身就可能是识别失败的直接原因");
        return;
    };
    let text = String::from_utf8_lossy(&jpg[s..e]);
    println!("--- XMP 关键字段(XMP 共 {} bytes)---", e - s);
    for line in text.lines() {
        let l = line.trim();
        if l.contains("MotionPhoto")
            || l.contains("MicroVideo")
            || l.contains("Container")
            || l.contains("rdf:li")
            || l.contains("xmlns")
        {
            println!("{l}");
        }
    }
    println!("--- 两条定位规则换算 ---");
    for tag in [
        "<GCamera:MicroVideoOffset>",
        "<MotionPhoto:MicroVideoOffset>",
    ] {
        let Some(p) = text.find(tag) else { continue };
        let rest = &text[p + tag.len()..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            println!("{tag} = (无数值)");
            continue;
        }
        match digits.parse::<usize>() {
            Ok(off) => {
                let vs = jpg.len() - off;
                let sig = if jpg.len() >= vs + 8 {
                    String::from_utf8_lossy(&jpg[vs + 4..vs + 8]).to_string()
                } else {
                    "?".into()
                };
                let eoi_ok = jpg[vs.saturating_sub(2)..vs] == [0xFF, 0xD9];
                println!(
                    "{tag} = {digits} → video_start = {vs},起点+4..+8 签名 = \"{sig}\"(ftyp 为正常),起点前 EOI = {eoi_ok}"
                );
            }
            Err(_) => println!("{tag} = \"{digits}\"(解析失败!前导零/非法数字)"),
        }
    }
}
