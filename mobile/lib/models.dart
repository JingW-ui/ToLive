/// 共享模型 —— 字段与桌面版 MediaCard/导出记录口径对齐。
library;

/// 素材库卡片(封面缺位 = poster 为空串,网格先上屏再补图,D27 模型)
class MediaCard {
  final String path;
  final String filename;
  /// 秒
  final double duration;
  final int size;
  final int mtime;
  /// MediaStore RELATIVE_PATH(如 DCIM/Camera/)—— 目录筛选依据(v2)
  final String bucket;
  /// 存储卷:external_primary = 手机;其余 = 相机存储(挂载的 SD 卡/USB 卷,D38)
  final String volume;
  String poster;

  MediaCard({
    required this.path,
    required this.filename,
    required this.duration,
    required this.size,
    required this.mtime,
    this.bucket = '',
    this.volume = 'external_primary',
    this.poster = '',
  });
}

/// 手机主存储卷名
const kPrimaryVolume = 'external_primary';

/// 展示格式化(素材库卡片与预览页共用)
extension MediaCardFmt on MediaCard {
  String get sizeLabel => fmtSize(size);
  String get dateLabel => fmtDateSec(mtime);
  String get durLabel => fmtDuration(duration);
}

String fmtSize(int n) {
  if (n >= 1 << 30) return '${(n / (1 << 30)).toStringAsFixed(1)}G';
  if (n >= 1 << 20) return '${(n / (1 << 20)).toStringAsFixed(0)}M';
  return '${(n / (1 << 10)).toStringAsFixed(0)}K';
}

/// MediaStore DATE_MODIFIED 与 MTP dateModified 单位都是「秒」
String fmtDateSec(int sec) {
  if (sec <= 0) return '未知时间';
  final d = DateTime.fromMillisecondsSinceEpoch(sec * 1000);
  final now = DateTime.now();
  final hm =
      '${d.hour.toString().padLeft(2, '0')}:${d.minute.toString().padLeft(2, '0')}';
  final sameDay = d.year == now.year && d.month == now.month && d.day == now.day;
  if (sameDay) return '今天 $hm';
  return '${d.month.toString().padLeft(2, '0')}-${d.day.toString().padLeft(2, '0')} $hm';
}

String fmtDuration(double t) {
  final s = t.round();
  if (s >= 3600) {
    return '${s ~/ 3600}:'
        '${((s % 3600) ~/ 60).toString().padLeft(2, '0')}:'
        '${(s % 60).toString().padLeft(2, '0')}';
  }
  return '${s ~/ 60}:${(s % 60).toString().padLeft(2, '0')}';
}

/// 导出记录(D13 同名配对落库)
class ExportRow {
  final String baseName;
  final String src;
  final List<String> uris;
  final DateTime at;
  /// 落库目录标签(相册子目录 / SAF 目录名);旧记录为空串
  final String dirLabel;

  ExportRow({
    required this.baseName,
    required this.src,
    required this.uris,
    required this.at,
    this.dirLabel = '',
  });

  Map<String, dynamic> toJson() => {
        'baseName': baseName,
        'src': src,
        'uris': uris,
        'at': at.millisecondsSinceEpoch,
        'dirLabel': dirLabel,
      };

  static ExportRow fromJson(Map<String, dynamic> j) => ExportRow(
        baseName: j['baseName'] as String,
        src: j['src'] as String,
        uris: (j['uris'] as List).cast<String>(),
        at: DateTime.fromMillisecondsSinceEpoch(j['at'] as int),
        dirLabel: j['dirLabel'] as String? ?? '',
      );
}

/// 导出进度(与桌面版 Progress/phase 事件同口径)
class ExportProgress {
  final int done;
  final int total;
  final String filename;
  /// "" | "analyze" | "export"
  final String phase;
  const ExportProgress({
    required this.done,
    required this.total,
    required this.filename,
    required this.phase,
  });
}
