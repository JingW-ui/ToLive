/// 局域网接收的原生面(D39):成对去重落库 + 接收页保持亮屏。
library;

import 'package:flutter/services.dart';

class LanChannel {
  static const _ch = MethodChannel('tolive/media');

  /// 成对写入相册 DCIM/ToLive/动图:同名同大小 → skip;同名不同大小 → 自动 _N 顺延。
  /// 返回 {status: saved|skip, uris?: [jpg, mp4], base?: 实际落库名}
  static Future<Map<String, dynamic>> writePairChecked(
    String coverP,
    String clipP,
    String base,
  ) async {
    final r = await _ch.invokeMethod('writePairChecked', {
      'jpegPath': coverP,
      'mp4Path': clipP,
      'baseName': base,
    });
    return (r as Map<Object?, Object?>).cast<String, dynamic>();
  }

  /// 接收窗口保持亮屏(FLAG_KEEP_SCREEN_ON,主线程设置)
  static Future<void> keepScreenOn(bool on) =>
      _ch.invokeMethod('keepScreenOn', {'on': on});
}
