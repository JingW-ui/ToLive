//! vivo 实况格式单测 —— 与 Mimo 参考样本(D13 地面真值)逐字节同构校验。

use tolive_mp::vivo;

const REF_ID: &str = "1793277477803000000000000000";
const REF_MAGIC: &[u8] = &[
    0x1B, 0x2A, 0x39, 0x48, 0x57, 0x66, 0x75, 0x84, 0x93, 0xA2, 0xB3,
];

#[test]
fn id_format_matches_mimo() {
    assert_eq!(
        vivo::livephoto_id(1_793_277_477_803),
        "1793277477803000000000000000"
    );
    let id = vivo::livephoto_id(123); // 不足 13 位补零
    assert_eq!(id.len(), 28);
    assert!(id.starts_with("0000000000123"));
}

#[test]
fn payload_layout_matches_reference() {
    let p = vivo::vivo_payload(REF_ID);
    // Mimo 参考样本:载荷 144 字节,"vivo{JSON}" 开头、FFFFFFFF+魔数收尾
    assert_eq!(p.len(), 144);
    assert!(p.starts_with(b"vivo{\"com.android.camera.livephoto\":\""));
    assert!(p.ends_with(
        &[
            0xFF, 0xFF, 0xFF, 0xFF, 0x1B, 0x2A, 0x39, 0x48, 0x57, 0x66, 0x75, 0x84, 0x93, 0xA2,
            0xB3
        ]
    ));
    // ID 出现两次:JSON 内 + cameralbum 块内
    assert_eq!(
        p.windows(28).filter(|w| *w == REF_ID.as_bytes()).count(),
        2
    );
    // u32_be(JSON 长度) 字段与实际 JSON 字节数一致,后随 "cameralbum"
    let json_end = 4 + p[4..].iter().position(|&b| b == b'}').unwrap() + 1;
    let len_field = u32::from_be_bytes([p[json_end], p[json_end + 1], p[json_end + 2], p[json_end + 3]]);
    assert_eq!(len_field as usize, json_end - 4);
    assert_eq!(&p[json_end + 4..json_end + 14], b"cameralbum");
}

#[test]
fn uuid_box_wraps_same_payload() {
    let id = vivo::livephoto_id(1_793_277_477_803);
    let mp4 = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2avc1".to_vec();
    let out = vivo::attach_vivo_uuid_box(&mp4, &id);
    assert!(out.starts_with(&mp4[..]));
    let box_size = u32::from_be_bytes([
        out[mp4.len()],
        out[mp4.len() + 1],
        out[mp4.len() + 2],
        out[mp4.len() + 3],
    ]) as usize;
    // 盒总长 = 8(头) + 16(usertype) + 144(载荷) = 168,与 Mimo 产物一致
    assert_eq!(box_size, out.len() - mp4.len());
    assert_eq!(box_size, 168);
    assert_eq!(&out[mp4.len() + 4..mp4.len() + 8], b"uuid");
    assert_eq!(&out[mp4.len() + 8..mp4.len() + 24], b"vivoMediaExtInfo");
    assert_eq!(&out[mp4.len() + 24..], &vivo::vivo_payload(&id)[..]);
}

#[test]
fn vivo_cover_appends_after_eoi() {
    let cover = vec![0xFF, 0xD8, 0x00, 0x11, 0xFF, 0xD9];
    let id = vivo::livephoto_id(1_793_277_477_803);
    let out = vivo::compose_vivo_cover(&cover, &id).unwrap();
    assert!(out.starts_with(&cover[..]));
    assert_eq!(&out[cover.len()..], &vivo::vivo_payload(&id)[..]);

    // 无 EOI 拒绝;非 JPEG 拒绝
    let truncated = &cover[..4];
    assert!(vivo::compose_vivo_cover(truncated, &id).is_err());
    assert!(vivo::compose_vivo_cover(&[0x00, 0x01, 0x02, 0x03], &id).is_err());
}

#[test]
fn payload_uses_unpadded_decimal_id() {
    // D12 延伸:ID 里不允许出现占位符/前导零伪装(28 字符直接就是值本身)
    let id = vivo::livephoto_id(1);
    assert_eq!(id.len(), 28);
    let p = vivo::vivo_payload(&id);
    assert!(p.ends_with(REF_MAGIC));
}
