//! vivo 实况照片格式(D13:Mimo 兼容配对,地面真值逐字节核实)。
//!
//! 交付为**两个同名文件**(`<stem>.jpg` + `<stem>.mp4`),各带同一份 144 字节实况凭据:
//!
//! ```text
//! "vivo" + JSON + u32_be(json_len) + "cameralbum" + 21 00 00 00 2F + ID(28) + FF FF FF FF + 魔数(11)
//! JSON = {"com.android.camera.livephoto":"<ID>","version":2014}
//! 魔数 = 1B 2A 39 48 57 66 75 84 93 A2 B3(三份参考样本逐字节一致)
//! ```
//!
//! - JPEG 侧:凭据紧跟 EOI 追加;
//! - MP4 侧:同一份凭据包在**顶层 `uuid` 盒**(usertype `vivoMediaExtInfo`,总长
//!   8 + 16 + 144 = 0xA8,与 Mimo 产物一致)里,追加在文件末尾;
//! - 配对 = 同名 + 双端同 ID(28 字符,13 位 unix 毫秒 + 15 个 0,与 Mimo 同构)。
//!
//! GCamera 单文件合成(compose 模块)保留给小米/三星目标(D13)。

use crate::compose::ComposeError;

/// uuid 盒 usertype(vivo 私有扩展标识,16 字节)
pub const VIVO_UUID_USER_TYPE: &[u8] = b"vivoMediaExtInfo";

/// 凭据尾部固定魔数(vivo 相机 / Mimo 导出三份样本逐字节一致)
const TRAILER_MAGIC: &[u8] = &[
    0x1B, 0x2A, 0x39, 0x48, 0x57, 0x66, 0x75, 0x84, 0x93, 0xA2, 0xB3,
];

/// 生成 28 字符 livephoto ID(Mimo 同构:13 位 unix 毫秒 + 15 个 0)。
pub fn livephoto_id(now_unix_millis: u128) -> String {
    format!("{now_unix_millis:013}{}", "0".repeat(15))
}

/// 实况凭据载荷(两端同一份;28 字符 ID 下总长 144 字节,与 Mimo 产物逐字节同构)。
pub fn vivo_payload(id: &str) -> Vec<u8> {
    assert_eq!(id.len(), 28, "livephoto ID 必须为 28 字符");
    let json = format!("{{\"com.android.camera.livephoto\":\"{id}\",\"version\":2014}}");
    let mut v = Vec::with_capacity(4 + json.len() + 4 + 10 + 5 + 28 + 4 + TRAILER_MAGIC.len());
    v.extend_from_slice(b"vivo");
    v.extend_from_slice(json.as_bytes());
    v.extend_from_slice(&(json.len() as u32).to_be_bytes());
    v.extend_from_slice(b"cameralbum");
    v.extend_from_slice(&[0x21, 0x00, 0x00, 0x00, 0x2F]);
    v.extend_from_slice(id.as_bytes());
    v.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    v.extend_from_slice(TRAILER_MAGIC);
    v
}

/// 封面侧合成:JPEG(以 EOI 结尾)+ 实况凭据。
pub fn compose_vivo_cover(cover_jpeg: &[u8], id: &str) -> Result<Vec<u8>, ComposeError> {
    if cover_jpeg.len() < 4 || cover_jpeg[0] != 0xFF || cover_jpeg[1] != 0xD8 {
        return Err(ComposeError::NotAJpeg);
    }
    if !cover_jpeg.ends_with(&[0xFF, 0xD9]) {
        return Err(ComposeError::NoEoi);
    }
    let mut out = cover_jpeg.to_vec();
    out.extend_from_slice(&vivo_payload(id));
    Ok(out)
}

/// 视频侧合成:MP4 + 顶层 uuid 盒(vivoMediaExtInfo)包裹同一份凭据。
pub fn attach_vivo_uuid_box(mp4: &[u8], id: &str) -> Vec<u8> {
    let payload = vivo_payload(id);
    let mut out = mp4.to_vec();
    out.extend_from_slice(&((8 + VIVO_UUID_USER_TYPE.len() + payload.len()) as u32).to_be_bytes());
    out.extend_from_slice(b"uuid");
    out.extend_from_slice(VIVO_UUID_USER_TYPE);
    out.extend_from_slice(&payload);
    out
}
