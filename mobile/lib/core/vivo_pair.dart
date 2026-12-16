/// vivo 实况照片凭据合成(D13:Mimo 兼容配对,与 crates/tolive-mp/src/vivo.rs 逐字节对齐)。
///
/// 交付为两个同名文件(`<stem>.jpg` + `<stem>.mp4`),各带同一份 144 字节实况凭据:
///
/// ```text
/// "vivo" + JSON + u32_be(json_len) + "cameralbum" + 21 00 00 00 2F + ID(28) +
/// FF FF FF FF + 魔数(11)
/// JSON = {"com.android.camera.livephoto":"<ID>","version":2014}
/// 魔数 = 1B 2A 39 48 57 66 75 84 93 A2 B3(三份参考样本逐字节一致)
/// ```
///
/// - JPEG 侧:凭据紧跟 EOI 追加;
/// - MP4 侧:同一份凭据包在顶层 `uuid` 盒(usertype `vivoMediaExtInfo`)里,追加在文件末尾;
/// - 配对 = 同名 + 双端同 ID(28 字符,13 位 unix 毫秒 + 15 个 0,与 Mimo 同构)。
///
/// 纯逻辑、零 IO:字节由调用方写回临时文件,再交平台通道落库。
library;

import 'dart:convert';
import 'dart:typed_data';

/// uuid 盒 usertype(vivo 私有扩展标识,16 字节)
const String vivoUuidUserType = 'vivoMediaExtInfo';

/// 凭据尾部固定魔数(vivo 相机 / Mimo 导出三份样本逐字节一致)
const List<int> trailerMagic = [
  0x1B, 0x2A, 0x39, 0x48, 0x57, 0x66, 0x75, 0x84, 0x93, 0xA2, 0xB3,
];

/// 生成 28 字符 livephoto ID(Mimo 同构:13 位 unix 毫秒 + 15 个 0)。
String livephotoId(int nowUnixMillis) =>
    '${nowUnixMillis.toString().padLeft(13, '0')}${'0' * 15}';

/// 实况凭据载荷(两端同一份;28 字符 ID 下总长 144 字节,与 Mimo 产物逐字节同构)。
List<int> vivoPayload(String id) {
  if (id.length != 28) {
    throw ArgumentError('livephoto ID 必须为 28 字符,实际 ${id.length}');
  }
  final json =
      '{"com.android.camera.livephoto":"$id","version":2014}';
  final jsonBytes = utf8.encode(json);
  final out = BytesBuilder();
  out.add(utf8.encode('vivo'));
  out.add(jsonBytes);
  // u32_be(json 长度)
  out.add(_u32be(jsonBytes.length));
  out.add(utf8.encode('cameralbum'));
  out.add(const [0x21, 0x00, 0x00, 0x00, 0x2F]);
  out.add(utf8.encode(id));
  out.add(const [0xFF, 0xFF, 0xFF, 0xFF]);
  out.add(trailerMagic);
  return out.toBytes();
}

/// 封面侧合成:JPEG(以 EOI 结尾)+ 实况凭据。
/// 校验 SOI/EOI;输入不合规抛 [FormatException],与 Rust compose_vivo_cover 语义一致。
List<int> composeVivoCover(List<int> coverJpeg, String id) {
  if (coverJpeg.length < 4 ||
      coverJpeg[0] != 0xFF ||
      coverJpeg[1] != 0xD8) {
    throw const FormatException('NotAJpeg:不是 JPEG(SOI 缺失)');
  }
  if (coverJpeg.length < 2 ||
      coverJpeg[coverJpeg.length - 2] != 0xFF ||
      coverJpeg[coverJpeg.length - 1] != 0xD9) {
    throw const FormatException('NoEoi:JPEG 未以 EOI 结尾');
  }
  return [...coverJpeg, ...vivoPayload(id)];
}

/// 视频侧合成:MP4 + 顶层 uuid 盒(vivoMediaExtInfo)包裹同一份凭据。
List<int> attachVivoUuidBox(List<int> mp4, String id) {
  final payload = vivoPayload(id);
  final boxBodyLen = 16 + payload.length; // usertype(16) + payload
  final boxSize = 8 + boxBodyLen; // 8 = 盒长(4) + type(4)
  final out = BytesBuilder();
  out.add(mp4);
  out.add(_u32be(boxSize));
  out.add(utf8.encode('uuid'));
  out.add(utf8.encode(vivoUuidUserType)); // 16 字节,不足补 0
  out.add(payload);
  return out.toBytes();
}

/// u32 大端写入(MP4 盒长 / JSON 长度均为大端)。
List<int> _u32be(int v) {
  final bd = ByteData(4);
  bd.setUint32(0, v, Endian.big);
  return bd.buffer.asUint8List();
}
