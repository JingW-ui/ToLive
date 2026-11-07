//! 最小 JPEG 段解析:在 SOI 与既有 APP0/APP1 前缀之后插入 XMP APP1;校验 SOI/EOI。
//!
//! 只走段结构、不碰熵数据;插入后 JPEG 的其余字节保持不变(源封面字节级保真)。

use std::ops::Range;

use crate::compose::ComposeError;

/// XMP APP1 的 section 头(Adobe 规范,含结尾 NUL)
pub(crate) const XMP_APP1_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

#[derive(Debug)]
pub struct InjectedJpeg {
    pub data: Vec<u8>,
    /// XMP packet 内容(不含 APP1 段头)在 `data` 中的字节区间
    pub xmp_range: Range<usize>,
}

/// 在封面 JPEG 的 APP0/APP1 前缀之后插入 XMP APP1。
/// 前置条件:新鲜抽取的封面尚无 XMP(重复注入的改写语义留给 M4 画廊路径)。
pub fn insert_xmp_app1(jpeg: &[u8], xmp_packet: &[u8]) -> Result<InjectedJpeg, ComposeError> {
    if jpeg.len() < 4 || jpeg[0] != 0xFF || jpeg[1] != 0xD8 {
        return Err(ComposeError::NotAJpeg);
    }
    if !jpeg.ends_with(&[0xFF, 0xD9]) {
        return Err(ComposeError::NoEoi);
    }
    let mut i = 2usize;
    while i + 4 <= jpeg.len() && jpeg[i] == 0xFF && (jpeg[i + 1] == 0xE0 || jpeg[i + 1] == 0xE1) {
        let len = u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]) as usize;
        if len < 2 || i + 2 + len > jpeg.len() {
            return Err(ComposeError::MalformedJpeg);
        }
        i += 2 + len;
    }
    if i + 1 >= jpeg.len() || jpeg[i] != 0xFF {
        return Err(ComposeError::MalformedJpeg);
    }

    let seg_len = 2 + XMP_APP1_HEADER.len() + xmp_packet.len();
    if seg_len > 0xFFFF {
        return Err(ComposeError::XmpTooLarge);
    }
    let mut out = Vec::with_capacity(jpeg.len() + 2 + seg_len);
    out.extend_from_slice(&jpeg[..i]);
    out.extend_from_slice(&[0xFF, 0xE1]);
    out.extend_from_slice(&(seg_len as u16).to_be_bytes());
    out.extend_from_slice(XMP_APP1_HEADER);
    let xmp_start = out.len();
    out.extend_from_slice(xmp_packet);
    let xmp_end = out.len();
    out.extend_from_slice(&jpeg[i..]);
    Ok(InjectedJpeg {
        data: out,
        xmp_range: xmp_start..xmp_end,
    })
}

/// 定位合成文件中的 XMP APP1 内容区间(从 SOI 起按段结构走,不扫熵数据)
pub(crate) fn find_xmp_packet(jpg: &[u8]) -> Result<Range<usize>, ComposeError> {
    if jpg.len() < 4 || jpg[0] != 0xFF || jpg[1] != 0xD8 {
        return Err(ComposeError::NotAJpeg);
    }
    let mut i = 2usize;
    while i + 4 <= jpg.len() && jpg[i] == 0xFF && matches!(jpg[i + 1], 0xE0 | 0xE1) {
        let len = u16::from_be_bytes([jpg[i + 2], jpg[i + 3]]) as usize;
        if len < 2 || i + 2 + len > jpg.len() {
            return Err(ComposeError::MalformedJpeg);
        }
        let seg_end = i + 2 + len;
        let header_end = i + 4 + XMP_APP1_HEADER.len();
        if jpg[i + 1] == 0xE1
            && seg_end >= header_end
            && &jpg[i + 4..header_end] == XMP_APP1_HEADER
        {
            return Ok(header_end..seg_end);
        }
        i = seg_end;
    }
    Err(ComposeError::XmpMissing)
}
