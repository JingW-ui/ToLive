//! 安卓动态照片 XMP 双轨模板(PRD §9.2.1/§9.2.2 + dev-decisions D10/D11/D12)。
//!
//! 一份 packet 同时携带三组互相独立的信息:
//! - GCamera v2(Samsung mpv2 主轨):`MotionPhoto / MotionPhotoVersion / MotionPhotoPresentationTimestampUs`;
//! - GCamera v1(vivo 主读):`MicroVideo / MicroVideoVersion / MicroVideoOffset`,
//!   offset 语义 = 从文件尾回退到视频起点的距离 = 追加视频段的字节数(dev-decisions D11);
//! - PRD §9.2.1 字面的 motionphoto 命名空间:兼容按字段名 grep 的读取端。
//!
//! 另带 GContainer Container/Directory(Samsung mpv2 的 Item 清单)。
//!
//! 数值一律写**无填充十进制**(D12):D11 勘误后 offset = 视频段长度,合成前已知,
//! 不再需要占位符;且部分读取端按 base-0 解析数字,前导零会被当八进制、遇 8/9 即失败。

/// 生成 XMP packet。`video_len` = 追加视频段的字节数(即 MicroVideoOffset)。
pub fn build_motion_xmp(video_len: usize) -> Vec<u8> {
    // 模板中的三处 `{}` 均为 video_len(offset 两处 + mpv2 Item:Length 一处)
    PACKET_TEMPLATE.replace("{}", &video_len.to_string()).into_bytes()
}

const PACKET_TEMPLATE: &str = concat!(
    "<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n",
    "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\" x:xmptk=\"ToLive 0.1.0\">\n",
    " <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n",
    "  <rdf:Description rdf:about=\"\"\n",
    "    xmlns:GCamera=\"http://ns.google.com/photos/1.0/camera/\"\n",
    "    xmlns:Container=\"http://ns.google.com/photos/1.0/container/\"\n",
    "    xmlns:Item=\"http://ns.google.com/photos/1.0/container/item/\"\n",
    "    xmlns:MotionPhoto=\"http://ns.google.com/photos/1.0/motionphoto/\">\n",
    "   <GCamera:MotionPhoto>1</GCamera:MotionPhoto>\n",
    "   <GCamera:MotionPhotoVersion>1</GCamera:MotionPhotoVersion>\n",
    "   <GCamera:MotionPhotoPresentationTimestampUs>-1</GCamera:MotionPhotoPresentationTimestampUs>\n",
    "   <GCamera:MicroVideo>1</GCamera:MicroVideo>\n",
    "   <GCamera:MicroVideoVersion>1</GCamera:MicroVideoVersion>\n",
    "   <GCamera:MicroVideoOffset>{}</GCamera:MicroVideoOffset>\n",
    "   <MotionPhoto:MotionPhoto>true</MotionPhoto:MotionPhoto>\n",
    "   <MotionPhoto:MotionPhotoVersion>1</MotionPhoto:MotionPhotoVersion>\n",
    "   <MotionPhoto:MicroVideo>true</MotionPhoto:MicroVideo>\n",
    "   <MotionPhoto:MicroVideoVersion>1</MotionPhoto:MicroVideoVersion>\n",
    "   <MotionPhoto:MicroVideoOffset>{}</MotionPhoto:MicroVideoOffset>\n",
    "   <Container:Container>\n",
    "    <Container:Directory>\n",
    "     <rdf:Seq>\n",
    "      <rdf:li Item:Mime=\"image/jpeg\" Item:Semantic=\"Primary\" Item:Length=\"0\" Item:Padding=\"0\"/>\n",
    "      <rdf:li Item:Mime=\"video/mp4\" Item:Semantic=\"MotionPhoto\" Item:Length=\"{}\" Item:Padding=\"0\"/>\n",
    "     </rdf:Seq>\n",
    "    </Container:Directory>\n",
    "   </Container:Container>\n",
    "  </rdf:Description>\n",
    " </rdf:RDF>\n",
    "</x:xmpmeta>\n",
    "<?xpacket end=\"w\"?>\n",
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_written_unpadded() {
        let packet = build_motion_xmp(8_483_766);
        let s = String::from_utf8(packet).unwrap();
        assert!(s.contains("<GCamera:MicroVideoOffset>8483766</GCamera:MicroVideoOffset>"));
        assert!(s.contains("<MotionPhoto:MicroVideoOffset>8483766</MotionPhoto:MicroVideoOffset>"));
        assert!(s.contains("Item:Length=\"8483766\""));
        assert!(!s.contains("OFFSET"), "不应再有占位符残留");
        assert!(!s.contains("0008483766"), "不允许前导零补齐(D12)");
    }

    #[test]
    fn packet_is_wellformed() {
        let xmp = build_motion_xmp(123);
        assert!(xmp.starts_with(b"<?xpacket begin="));
        assert!(xmp.ends_with(b"<?xpacket end=\"w\"?>\n"));
        assert!(std::str::from_utf8(&xmp).is_ok());
    }
}
