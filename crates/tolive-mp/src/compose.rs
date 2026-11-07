//! 安卓动态照片合成:封面 JPEG + 注入 XMP + 尾部追加 MP4,单文件输出(PRD §9.2)。
//!
//! `MicroVideoOffset` / `Item:Length` 用实测字节数原位替换 XMP 占位符。
//! `MicroVideoOffset` = 从文件尾回退到视频起点的距离 = 视频段字节数(Google 规范语义,
//! PRD §9.2.1 字面主张「等于封面字节数」系勘误,见 dev-decisions D11)。
//! 视频段紧跟 JPEG EOI,不加黑帧也不加对齐填充(§9.2.2 小米探针约束)。

use std::ops::Range;

use crate::jpeg::{self, InjectedJpeg};
use crate::xmp;

/// 合成/拆分失败原因
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComposeError {
    /// 输入不是以 SOI 开头的 JPEG
    NotAJpeg,
    /// JPEG 未以 EOI 结尾(可能被截断)
    NoEoi,
    /// JPEG 段结构异常(标记越界 / 段长度非法)
    MalformedJpeg,
    /// XMP packet 超出 APP1 段 64KB 上限
    XmpTooLarge,
    /// 文件中找不到 XMP APP1
    XmpMissing,
    /// XMP 中找不到 MicroVideoOffset 字段
    OffsetFieldMissing,
    /// offset 数值与文件结构矛盾
    BadOffset,
    /// 视频段为空
    EmptyVideo,
    /// 占位符在 XMP 中未找到
    TokenNotFound,
    /// 占位符出现多于一次(会替换错)
    TokenDuplicated,
    /// 占位符与替换值宽度不一致
    TokenWidthMismatch,
}

impl std::fmt::Display for ComposeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            ComposeError::NotAJpeg => "输入不是 JPEG(缺少 SOI)",
            ComposeError::NoEoi => "JPEG 未以 EOI 结尾",
            ComposeError::MalformedJpeg => "JPEG 段结构异常",
            ComposeError::XmpTooLarge => "XMP 超出 APP1 64KB 上限",
            ComposeError::XmpMissing => "未找到 XMP APP1",
            ComposeError::OffsetFieldMissing => "XMP 中缺少 MicroVideoOffset",
            ComposeError::BadOffset => "MicroVideoOffset 与文件结构矛盾",
            ComposeError::EmptyVideo => "视频段为空",
            ComposeError::TokenNotFound => "XMP 占位符未找到",
            ComposeError::TokenDuplicated => "XMP 占位符出现多次",
            ComposeError::TokenWidthMismatch => "占位符与替换值宽度不一致",
        };
        f.write_str(s)
    }
}

impl std::error::Error for ComposeError {}

/// 合成安卓动态照片:`<name>.jpg` = 封面 JPEG(含 XMP APP1)+ 追加 MP4 段。
///
/// 确定性:同输入产出逐字节一致(无随机、无时间戳)。
pub fn compose_motion_photo_jpg(
    cover_jpeg: &[u8],
    video_mp4: &[u8],
) -> Result<Vec<u8>, ComposeError> {
    if video_mp4.is_empty() {
        return Err(ComposeError::EmptyVideo);
    }
    let InjectedJpeg { data, xmp_range } =
        jpeg::insert_xmp_app1(cover_jpeg, &xmp::build_motion_xmp())?;
    let mut data = data;
    // MicroVideoOffset 语义(dev-decisions D11 勘误):从文件尾回退到视频起点的距离
    // = 追加视频段的字节数(零 padding 时严格相等);相册按 video_start = size − offset 定位
    let video_s = format!("{:010}", video_mp4.len());
    patch_token(
        &mut data,
        xmp_range.clone(),
        xmp::TOKEN_MICRO_VIDEO_OFFSET,
        video_s.as_bytes(),
    )?;
    patch_token(
        &mut data,
        xmp_range.clone(),
        xmp::TOKEN_MOTION_PHOTO_OFFSET,
        video_s.as_bytes(),
    )?;
    patch_token(&mut data, xmp_range, xmp::TOKEN_ITEM_LENGTH, video_s.as_bytes())?;
    data.extend_from_slice(video_mp4);
    Ok(data)
}

/// 把合成文件拆回(封面 JPEG 含 XMP,视频段),供自检与「重试」流程使用。
pub fn split_motion_photo_jpg(jpg: &[u8]) -> Result<(Vec<u8>, Vec<u8>), ComposeError> {
    if jpg.len() < 4 || jpg[0] != 0xFF || jpg[1] != 0xD8 {
        return Err(ComposeError::NotAJpeg);
    }
    let xmp_range = jpeg::find_xmp_packet(jpg)?;
    let offset =
        find_dec_after(jpg, &xmp_range, b"<GCamera:MicroVideoOffset>").ok_or(ComposeError::OffsetFieldMissing)?;
    if offset == 0 || offset > jpg.len() - 2 {
        return Err(ComposeError::BadOffset);
    }
    let video_start = jpg.len() - offset;
    if jpg[video_start - 2..video_start] != [0xFF, 0xD9] {
        return Err(ComposeError::NoEoi);
    }
    let cover = jpg[..video_start].to_vec();
    let video = jpg[video_start..].to_vec();
    Ok((cover, video))
}

/// 在 XMP 区间内定位 `tag` 之后的十进制数字并解析
fn find_dec_after(jpg: &[u8], range: &Range<usize>, tag: &[u8]) -> Option<usize> {
    let scope = jpg.get(range.clone())?;
    let pos = find(scope, tag)?;
    let start = pos + tag.len();
    let mut end = start;
    while end < scope.len() && scope[end].is_ascii_digit() {
        end += 1;
    }
    if end == start {
        return None;
    }
    std::str::from_utf8(&scope[start..end]).ok()?.parse().ok()
}

/// 在 `range` 内定位唯一占位符并原位覆写为等宽十进制值
fn patch_token(
    data: &mut [u8],
    range: Range<usize>,
    token: &[u8],
    value: &[u8],
) -> Result<(), ComposeError> {
    if value.len() != token.len() {
        return Err(ComposeError::TokenWidthMismatch);
    }
    let scope = &mut data[range];
    let pos = find(scope, token).ok_or(ComposeError::TokenNotFound)?;
    if find(&scope[pos + token.len()..], token).is_some() {
        return Err(ComposeError::TokenDuplicated);
    }
    scope[pos..pos + value.len()].copy_from_slice(value);
    Ok(())
}

pub(crate) fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}
