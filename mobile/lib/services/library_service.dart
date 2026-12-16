/// 素材库服务:扫描 + 封面后台补齐(D27 模型,缓存键与桌面版同源)
/// + v2 分源/目录聚合/排序纯逻辑(单测覆盖)。
library;

import 'dart:io';

import '../core/fnv1a.dart';
import '../core/mp4_meta.dart';
import '../models.dart';
import 'media_channel.dart';

class LibraryService {
  /// 扫描:MediaStore 全卷枚举(主存储 + 已挂载的相机存储卷 + 挂载目录直扫兜底,
  /// Kotlin 侧已按 (filename,size) 去重),时长缺位时用 mvhd 兜底(仅元数据,不解码)。
  /// volume != external_primary 的行 = 相机存储(D38),由 UI 归入「相机素材」页签。
  Future<List<MediaCard>> scan() async {
    final list = await MediaChannel.listVideos();
    return list.map((m) {
      var d = m.duration;
      if (d <= 0) {
        d = mp4Duration(m.path) ?? 0.0;
      }
      return MediaCard(
        path: m.path,
        filename: m.filename,
        duration: d,
        size: m.size,
        mtime: m.mtime,
        bucket: m.bucket,
        volume: m.volume,
      );
    }).toList();
  }

  /// 封面缓存路径:key = fnv1a(path|size|mtime),与桌面版 thumbs/<key>/poster.jpg 同源。
  String posterPath(Directory cacheRoot, MediaCard m) {
    final key = fnv1aHex('${m.path}|${m.size}|${m.mtime}');
    return '${cacheRoot.path}${Platform.pathSeparator}posters'
        '${Platform.pathSeparator}$key.jpg';
  }

  /// 后台补封面:4 路并发、逐张回调 onReady(网格先上屏再补图)。
  /// 返回补齐张数;导出中的让路语义由调用方控制(安卓端导出串行,不做让路)。
  Future<int> genPosters(
    List<MediaCard> cards,
    Directory cacheRoot, {
    void Function(MediaCard, String)? onReady,
  }) async {
    final jobs = <MediaCard>[];
    for (final m in cards) {
      if (m.poster.isEmpty && m.duration > 0) {
        final p = posterPath(cacheRoot, m);
        if (!File(p).existsSync()) {
          jobs.add(m);
          continue;
        }
        m.poster = p;
        onReady?.call(m, p);
      }
    }
    var ok = 0;
    for (var i = 0; i < jobs.length; i += 4) {
      final chunk = jobs.sublist(i, (i + 4).clamp(0, jobs.length));
      final results = await Future.wait(chunk.map((m) async {
        // 取帧时刻 min(0.25T, 2s):跳过片头黑场又足够靠前(Concat poster_instant)
        final at = (m.duration * 0.25).clamp(0.0, 2.0);
        final p = posterPath(cacheRoot, m);
        try {
          await MediaChannel.extractCover(m.path, at * 1000, p);
          return (m, p);
        } catch (_) {
          return null;
        }
      }));
      for (final r in results) {
        if (r == null) continue;
        final (m, p) = r;
        m.poster = p;
        ok++;
        onReady?.call(m, p);
      }
    }
    return ok;
  }
}

// ---------- 素材库 v2 纯逻辑(目录聚合 / 排序) ----------
// 分源口径(D36):「相机素材」= 相机内文件(UsbFile,连接后直连显示);
// 「内部素材」= 手机上的全部视频。按数据来源划分,不再用路径启发式。

/// 目录标签:DCIM/Camera/ → Camera;DCIM/ToLive/原片/ → ToLive/原片;Movies/ → Movies
String folderLabel(String bucket) {
  var segs = bucket.split('/').where((s) => s.isNotEmpty).toList();
  if (segs.isNotEmpty && segs.first.toUpperCase() == 'DCIM' && segs.length > 1) {
    segs = segs.sublist(1);
  }
  return segs.isEmpty ? '其他' : segs.join('/');
}

/// 排序口径(素材库右上角入口,默认最近优先)
enum SortMode {
  recent('最近优先'),
  oldest('最早优先'),
  largest('最大在前'),
  longest('最长在前');

  final String label;
  const SortMode(this.label);
}

/// 就地排序(列表量级 ≤ 千级,内存完成)
void sortCards(List<MediaCard> cards, SortMode mode) {
  switch (mode) {
    case SortMode.recent:
      cards.sort((a, b) => b.mtime.compareTo(a.mtime));
    case SortMode.oldest:
      cards.sort((a, b) => a.mtime.compareTo(b.mtime));
    case SortMode.largest:
      cards.sort((a, b) => b.size.compareTo(a.size));
    case SortMode.longest:
      cards.sort((a, b) => b.duration.compareTo(a.duration));
  }
}

/// 目录 chips(单选):首项「全部」带总数,其余按数量降序
List<(String, int)> folderChips(List<MediaCard> cards) {
  final count = <String, int>{};
  for (final m in cards) {
    final k = folderLabel(m.bucket);
    count[k] = (count[k] ?? 0) + 1;
  }
  final entries = count.entries.toList()
    ..sort((a, b) => b.value.compareTo(a.value));
  return [('全部', cards.length), ...entries.map((e) => (e.key, e.value))];
}
