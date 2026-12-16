/// FNV-1a 64 位十六进制 —— 与 crates/tolive-core/src/db.rs 的 fnv1a_hex 逐位一致,
/// 封面缓存键(path|size|mtime)两端同源。
library;

import 'dart:convert';
import 'dart:typed_data';

String fnv1aHex(String s) {
  var h = 0xcbf29ce484222325;
  final bytes = Uint8List.fromList(utf8.encode(s));
  for (final b in bytes) {
    h ^= b;
    h = h * 0x00000100000001b3; // Dart VM int 乘法自然回卷 64 位
  }
  // 64 位无符号十六进制(负数表示时先转无符号)
  return BigInt.from(h).toUnsigned(64).toRadixString(16).padLeft(16, '0');
}
