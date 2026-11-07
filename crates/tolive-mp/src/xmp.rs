//! 安卓动态照片 XMP 双轨模板(PRD §9.2.1/§9.2.2 + dev-decisions D10)。
//!
//! 一份 packet 同时携带三组互相独立的信息:
//! - GCamera v2(Samsung mpv2 主轨):`MotionPhoto / MotionPhotoVersion / MotionPhotoPresentationTimestampUs`;
//! - GCamera v1(vivo 主读):`MicroVideo / MicroVideoVersion / MicroVideoOffset`,
//!   offset 语义 = 从文件尾回退到视频起点的距离 = 追加视频段的字节数(dev-decisions D11);
//! - PRD §9.2.1 字面的 motionphoto 命名空间:兼容按字段名 grep 的读取端。
//!
//! 另带 GContainer Container/Directory(Samsung mpv2 的 Item 清单)。
//!
//! 三处数值用 10 字节 ASCII 占位符([`TOKEN_MICRO_VIDEO_OFFSET`] 等),合成时按实测
//! 字节数原位替换;占位符与替换值等宽,XMP 总长不变、offset 计算不被扰动。

/// `GCamera:MicroVideoOffset` 占位符(= 视频段字节数,即从文件尾回退到视频起点的距离)
pub const TOKEN_MICRO_VIDEO_OFFSET: &[u8] = b"OFFSET0000";
/// PRD §9.2.1 motionphoto 命名空间下同义字段的占位符(与上者同值)
pub const TOKEN_MOTION_PHOTO_OFFSET: &[u8] = b"OFFSET0001";
/// mpv2 `Item:Length`(= 追加视频段字节数)占位符
pub const TOKEN_ITEM_LENGTH: &[u8] = b"LENGTH0001";

const PACKET: &str = concat!(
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
    "   <GCamera:MicroVideoOffset>OFFSET0000</GCamera:MicroVideoOffset>\n",
    "   <MotionPhoto:MotionPhoto>true</MotionPhoto:MotionPhoto>\n",
    "   <MotionPhoto:MotionPhotoVersion>1</MotionPhoto:MotionPhotoVersion>\n",
    "   <MotionPhoto:MicroVideo>true</MotionPhoto:MicroVideo>\n",
    "   <MotionPhoto:MicroVideoVersion>1</MotionPhoto:MicroVideoVersion>\n",
    "   <MotionPhoto:MicroVideoOffset>OFFSET0001</MotionPhoto:MicroVideoOffset>\n",
    "   <Container:Container>\n",
    "    <Container:Directory>\n",
    "     <rdf:Seq>\n",
    "      <rdf:li Item:Mime=\"image/jpeg\" Item:Semantic=\"Primary\" Item:Length=\"0\" Item:Padding=\"0\"/>\n",
    "      <rdf:li Item:Mime=\"video/mp4\" Item:Semantic=\"MotionPhoto\" Item:Length=\"LENGTH0001\" Item:Padding=\"0\"/>\n",
    "     </rdf:Seq>\n",
    "    </Container:Directory>\n",
    "   </Container:Container>\n",
    "  </rdf:Description>\n",
    " </rdf:RDF>\n",
    "</x:xmpmeta>\n",
    "<?xpacket end=\"w\"?>\n",
);

/// 生成带占位符的 XMP packet(约 1.5KB,远小于 APP1 的 64KB 上限)
pub fn build_motion_xmp() -> Vec<u8> {
    PACKET.as_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_unique_and_fixed_width() {
        let xmp = build_motion_xmp();
        for token in [
            TOKEN_MICRO_VIDEO_OFFSET,
            TOKEN_MOTION_PHOTO_OFFSET,
            TOKEN_ITEM_LENGTH,
        ] {
            assert_eq!(token.len(), 10);
            assert_eq!(
                xmp.windows(10).filter(|w| *w == token).count(),
                1,
                "{token:?} 在模板中出现次数 ≠ 1"
            );
        }
    }

    #[test]
    fn packet_is_wellformed_ascii_prefix() {
        let xmp = build_motion_xmp();
        assert!(xmp.starts_with(b"<?xpacket begin="));
        assert!(xmp.ends_with(b"<?xpacket end=\"w\"?>\n"));
        assert!(std::str::from_utf8(&xmp).is_ok());
    }
}
