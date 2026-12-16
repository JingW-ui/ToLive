/// tolive/media 平台通道的类型化封装(MainActivity.kt 的镜像面)。
library;

import 'package:flutter/services.dart';

import '../models.dart';

class MediaChannel {
  static const MethodChannel _ch = MethodChannel('tolive/media');

  /// MediaStore 枚举 DCIM 视频(扫描,不解码)
  static Future<List<MediaCard>> listVideos() async {
    final list = (await _ch.invokeListMethod<Map>("listVideos"))!;
    return list
        .map((m) => MediaCard(
              path: m['path'] as String,
              filename: m['filename'] as String,
              duration: (m['durationMs'] as int) / 1000.0,
              size: m['size'] as int,
              mtime: m['mtime'] as int,
              bucket: m['bucket'] as String? ?? '',
              volume: m['volume'] as String? ?? 'external_primary',
            ))
        .toList();
  }

  /// 指定时刻缩放灰度帧;取不到帧返回 null(上层视为正常亮度)
  static Future<Uint8List?> extractGray(
    String path,
    double tMs, {
    required int w,
    required int h,
  }) async {
    return _ch.invokeMethod<Uint8List>('extractGray', {
      'path': path,
      'tMs': tMs,
      'w': w,
      'h': h,
    });
  }

  /// 单帧 JPEG 落盘(D27 海报),返回写出路径
  static Future<String> extractCover(
    String path,
    double tMs,
    String outPath, {
    int maxW = 480,
  }) async {
    final out = await _ch.invokeMethod<String>('extractCover', {
      'path': path,
      'tMs': tMs,
      'outPath': outPath,
      'maxW': maxW,
    });
    return out!;
  }

  /// 关键帧对齐流复制,返回 (outPath, snappedMs)
  static Future<({String outPath, int snappedMs})> cutWindow(
    String path,
    double startMs,
    double endMs,
    String outPath,
  ) async {
    final m = await _ch.invokeMapMethod<String, dynamic>('cutWindow', {
      'path': path,
      'startMs': startMs,
      'endMs': endMs,
      'outPath': outPath,
    });
    return (
      outPath: m!['outPath'] as String,
      snappedMs: m['snappedMs'] as int,
    );
  }

  /// D13 vivo 同名配对写入 DCIM/ToLive,返回 [jpegUri, mp4Uri]
  static Future<List<String>> writePair(
    String jpegPath,
    String mp4Path,
    String baseName,
  ) async {
    return (await _ch.invokeListMethod<String>('writePair', {
      'jpegPath': jpegPath,
      'mp4Path': mp4Path,
      'baseName': baseName,
    }))!;
  }

  /// 成对去重落库(本地导出用):同名同大小 → skip;同名不同大小 → `_N` 顺延。
  ///
  /// 目标目录二选一:
  /// - [relPath]:MediaStore 相对路径(如 `DCIM/ToLive/动图`);
  /// - [treeUri]:SAF 授权目录,DocumentFile 直写。
  /// 返回 {status: saved|skip, uris?: [jpg, mp4], base?: 实际落库名}。
  static Future<Map<String, dynamic>> writePairToDir(
    String jpegPath,
    String mp4Path,
    String baseName, {
    String? relPath,
    String? treeUri,
  }) async {
    final r = await _ch.invokeMapMethod<String, dynamic>('writePairChecked', {
      'jpegPath': jpegPath,
      'mp4Path': mp4Path,
      'baseName': baseName,
      'relPath': relPath,
      'treeUri': treeUri,
    });
    return (r ?? {}).cast<String, dynamic>();
  }

  /// 打开系统 SAF 目录选择器,返回 {treeUri, label};用户取消返回 null。
  static Future<Map<String, dynamic>?> pickExportDir() async {
    final r = await _ch.invokeMapMethod<String, dynamic>('pickDir');
    return r?.cast<String, dynamic>();
  }
}
