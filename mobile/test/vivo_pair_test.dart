/// vivo 凭据合成单测 —— 与 crates/tolive-mp/tests/vivo_format.rs 一一对应。
library;

import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:tolive/core/vivo_pair.dart';

const refId = '1793277477803000000000000000';
const refMagic = [
  0x1B, 0x2A, 0x39, 0x48, 0x57, 0x66, 0x75, 0x84, 0x93, 0xA2, 0xB3,
];

void main() {
  test('id 格式与 Mimo 同构', () {
    expect(livephotoId(1793277477803), refId);
    final id = livephotoId(123);
    expect(id.length, 28);
    expect(id.startsWith('0000000000123'), isTrue);
  });

  test('载荷布局对齐参考样本', () {
    final p = vivoPayload(refId);
    // Mimo 参考样本:载荷 144 字节,"vivo{JSON}" 开头、FFFFFFFF+魔数收尾
    expect(p.length, 144);
    final prefix = utf8.encode('vivo{"com.android.camera.livephoto":"');
    expect(p.sublist(0, prefix.length), prefix);
    expect(p.sublist(p.length - 15), [
      0xFF, 0xFF, 0xFF, 0xFF,
      ...refMagic,
    ]);
    // ID 出现两次:JSON 内 + cameralbum 块内
    var idHits = 0;
    final idBytes = utf8.encode(refId);
    for (var i = 0; i + 28 <= p.length; i++) {
      if (p.sublist(i, i + 28).join() == idBytes.join()) idHits++;
    }
    expect(idHits, 2);
    // u32_be(JSON 长度) 字段紧跟 "}" 之后,与实际 JSON 字节数一致,后随 "cameralbum"
    final jsonClose = p.indexOf('}'.codeUnits.first, 4);
    final lenAt = jsonClose + 1;
    final lenField = (p[lenAt] << 24) |
        (p[lenAt + 1] << 16) |
        (p[lenAt + 2] << 8) |
        p[lenAt + 3];
    expect(lenField, jsonClose + 1 - 4);
    expect(utf8.decode(p.sublist(lenAt + 4, lenAt + 14)), 'cameralbum');
  });

  test('uuid 盒包裹同一份载荷', () {
    final id = livephotoId(1793277477803);
    final mp4 = [0, 0, 0, 24, 0x66, 0x74, 0x79, 0x70];
    final out = attachVivoUuidBox(mp4, id);
    expect(out.sublist(0, mp4.length), mp4);
    final base = mp4.length;
    final boxSize = (out[base] << 24) |
        (out[base + 1] << 16) |
        (out[base + 2] << 8) |
        out[base + 3];
    // 盒总长 = 8(头) + 16(usertype) + 144(载荷) = 168,与 Mimo 产物一致
    expect(boxSize, out.length - base);
    expect(boxSize, 168);
    expect(utf8.decode(out.sublist(base + 4, base + 8)), 'uuid');
    expect(utf8.decode(out.sublist(base + 8, base + 24)), vivoUuidUserType);
    expect(out.sublist(base + 24), vivoPayload(id));
  });

  test('封面凭据追加在 EOI 之后', () {
    final cover = [0xFF, 0xD8, 0x00, 0x11, 0xFF, 0xD9];
    final id = livephotoId(1793277477803);
    final out = composeVivoCover(cover, id);
    expect(out.sublist(0, cover.length), cover);
    expect(out.sublist(cover.length), vivoPayload(id));

    // 无 EOI 拒绝;非 JPEG 拒绝
    expect(() => composeVivoCover(cover.sublist(0, 4), id), throwsFormatException);
    expect(() => composeVivoCover([0, 1, 2, 3], id), throwsFormatException);
  });

  test('载荷使用无填充十进制 ID', () {
    final id = livephotoId(1);
    expect(id.length, 28);
    expect(vivoPayload(id).sublist(vivoPayload(id).length - 11), refMagic);
  });
}
