//! 合成器 fuzz 夹具(PRD §9.2.2):随机 JPEG 长度、含/不含既有段、EXIF 方向位 1/3/6/8,
//! 验证 MicroVideoOffset == 封面实际字节数、产物可字节级拆回。

use tolive_core::XorShift64;
use tolive_mp::compose::{compose_motion_photo_jpg, split_motion_photo_jpg, ComposeError};
use tolive_mp::jpeg;
use tolive_mp::xmp;

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    h.windows(n.len()).position(|w| w == n)
}

/// 结构合法的合成 JPEG:SOI + JFIF APP0 + Exif APP1(方向位可变)+ 随机 APP2 + SOS + 熵数据 + EOI
fn synth_jpeg(rng: &mut XorShift64, body_len: usize, orientation: u8) -> Vec<u8> {
    let mut v = vec![0xFF, 0xD8];
    // JFIF APP0:marker(2) + len=0x0010(含 2 长度字节)+ 14 字节负载,共 18 字节
    v.extend_from_slice(&[
        0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 0x01, 0x01, 0x00, 0x00, 0x01, 0x00,
        0x01, 0x00, 0x00,
    ]);
    let mut exif = b"Exif\0\0".to_vec();
    // big-endian TIFF:IFD0 仅 1 项,tag=0x0112(Orientation),SHORT,值=orientation
    exif.extend_from_slice(&[
        0x4D, 0x4D, 0x00, 0x2A, 0, 0, 0, 8, 0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0,
        0, 0, 0, 0, 0,
    ]);
    v.extend_from_slice(&[0xFF, 0xE1]);
    v.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
    v.extend_from_slice(&exif);
    // 随机长度的 APP2 杂段
    let extra = (rng.next_f64() * 48.0) as usize;
    if extra > 0 {
        v.extend_from_slice(&[0xFF, 0xE2]);
        v.extend_from_slice(&((extra + 2) as u16).to_be_bytes());
        v.extend(std::iter::repeat_n(0xA5u8, extra));
    }
    // SOS 头 + 随机熵数据(允许出现 FF 序列,考验「按段结构走、不扫描」的实现)
    v.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x08, 0x01, 0x11, 0x00, 0x3F, 0x00]);
    for _ in 0..body_len {
        v.push(rng.next_u64() as u8);
    }
    v.extend_from_slice(&[0xFF, 0xD9]);
    v
}

/// 以 ftyp 开头的合成 MP4
fn synth_video(rng: &mut XorShift64, body_len: usize) -> Vec<u8> {
    let mut v = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2avc1".to_vec();
    for _ in 0..body_len {
        v.push(rng.next_u64() as u8);
    }
    v.extend_from_slice(b"moov");
    v
}

fn parse_dec_field(jpg: &[u8], tag: &[u8]) -> usize {
    let p = find(jpg, tag).expect("字段存在");
    let s = p + tag.len();
    let mut e = s;
    while e < jpg.len() && jpg[e].is_ascii_digit() {
        e += 1;
    }
    std::str::from_utf8(&jpg[s..e]).unwrap().parse().unwrap()
}

fn assert_roundtrip(cover: &[u8], video: &[u8]) {
    let out = compose_motion_photo_jpg(cover, video).expect("compose");
    assert!(video.len() >= 8 && &video[4..8] == b"ftyp");
    let (cover_back, video_back) = split_motion_photo_jpg(&out).expect("split");
    // 视频段逐字节一致;封面在前、紧跟 EOI,视频紧贴 EOI 之后(零 padding)
    assert_eq!(video_back, video, "拆回的视频段与输入不一致");
    assert_eq!(cover_back.len() + video_back.len(), out.len());
    assert!(cover_back.ends_with(&[0xFF, 0xD9]));
    // 双轨 offset 一致且等于视频段字节数(Google 规范:从文件尾回退到视频起点,D11 勘误)
    assert_eq!(
        parse_dec_field(&out, b"<GCamera:MicroVideoOffset>"),
        video.len()
    );
    assert_eq!(
        parse_dec_field(&out, b"<MotionPhoto:MicroVideoOffset>"),
        video.len()
    );
    // mpv2:MotionPhoto li 的 Item:Length == 视频字节数
    let li = find(&out, b"Item:Semantic=\"MotionPhoto\"").unwrap();
    assert_eq!(parse_dec_field(&out[li..], b"Item:Length=\""), video.len());
}

#[test]
fn roundtrip_across_orientations_and_sizes() {
    let mut rng = XorShift64::new(7);
    for orientation in [1u8, 3, 6, 8] {
        for body_len in [1usize, 100, 4096, 65535, 70_000, 131_072] {
            let cover = synth_jpeg(&mut rng, body_len, orientation);
            let video = synth_video(&mut rng, 8192);
            assert_roundtrip(&cover, &video);
        }
    }
}

#[test]
fn randomized_lengths_200_iterations() {
    let mut rng = XorShift64::new(2026);
    for _ in 0..200 {
        let orientation = [1u8, 3, 6, 8][((rng.next_f64() * 4.0) as usize) & 3];
        let cover_len = (rng.next_f64() * 200_000.0) as usize;
        let cover = synth_jpeg(&mut rng, cover_len, orientation);
        let video_len = 1 + (rng.next_f64() * 50_000.0) as usize;
        let video = synth_video(&mut rng, video_len);
        assert_roundtrip(&cover, &video);
    }
}

#[test]
fn compose_is_deterministic() {
    let mut rng = XorShift64::new(9);
    let cover = synth_jpeg(&mut rng, 1234, 6);
    let video = synth_video(&mut rng, 5000);
    let a = compose_motion_photo_jpg(&cover, &video).unwrap();
    let b = compose_motion_photo_jpg(&cover, &video).unwrap();
    assert_eq!(a, b);
}

#[test]
fn rejects_bad_inputs() {
    let video = synth_video(&mut XorShift64::new(1), 64);
    assert_eq!(
        compose_motion_photo_jpg(&[0x00, 0x01], &video),
        Err(ComposeError::NotAJpeg)
    );
    let mut truncated = synth_jpeg(&mut XorShift64::new(2), 64, 1);
    truncated.truncate(truncated.len() - 2);
    assert_eq!(
        compose_motion_photo_jpg(&truncated, &video),
        Err(ComposeError::NoEoi)
    );
    let cover = synth_jpeg(&mut XorShift64::new(3), 64, 1);
    assert_eq!(
        compose_motion_photo_jpg(&cover, &[]),
        Err(ComposeError::EmptyVideo)
    );
}

#[test]
fn insert_rejects_oversized_xmp() {
    let cover = synth_jpeg(&mut XorShift64::new(4), 64, 1);
    let big = vec![b'x'; 70_000];
    assert_eq!(
        jpeg::insert_xmp_app1(&cover, &big).unwrap_err(),
        ComposeError::XmpTooLarge
    );
}

#[test]
fn xmp_tokens_roundtrip_in_packet() {
    // 模板三占位符各自唯一、等宽 10 字节 —— patch 的前提
    let packet = xmp::build_motion_xmp();
    for token in [
        xmp::TOKEN_MICRO_VIDEO_OFFSET,
        xmp::TOKEN_MOTION_PHOTO_OFFSET,
        xmp::TOKEN_ITEM_LENGTH,
    ] {
        assert_eq!(packet.windows(10).filter(|w| *w == token).count(), 1);
    }
}
