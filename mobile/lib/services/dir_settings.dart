/// 导出目标目录设置:两种落点,持久化到应用支持目录 export_dir.json。
///
/// - [media]:写 MediaStore 相对路径(如 `DCIM/ToLive/动图`),相册可见、可被实况配对识别;
/// - [saf]:写系统 SAF 授权目录(tree uri),DocumentFile 直写;非媒体目录相册可能扫不到。
library;

import 'dart:convert';
import 'dart:io';

/// MediaStore 预设子目录(相对 DCIM/ToLive)
const List<(String label, String subDir)> kPresetDirs = [
  ('动图 · 相册', '动图'),
  ('原片 · 相册', '原片'),
];

/// 默认导出目录:DCIM/ToLive/动图(D13 成品子相册)
ExportDir defaultExportDir() =>
    ExportDir.media(relPath: '$_dcimRoot${kPresetDirs.first.$2}');

const String _dcimRoot = 'DCIM/ToLive/';

class ExportDir {
  /// `media` = MediaStore 相对路径;`saf` = SAF tree uri
  final String mode;

  /// media 模式:MediaStore 相对路径(以 `/` 结尾由通道补)
  final String relPath;

  /// saf 模式:授权目录 tree uri
  final String treeUri;

  /// 展示名(目录选择器/记录页用)
  final String label;

  const ExportDir._({
    required this.mode,
    required this.relPath,
    required this.treeUri,
    required this.label,
  });

  factory ExportDir.media({required String relPath, String? label}) =>
      ExportDir._(
        mode: 'media',
        relPath: relPath,
        treeUri: '',
        label: label ?? relPath,
      );

  factory ExportDir.saf({required String treeUri, required String label}) =>
      ExportDir._(
        mode: 'saf',
        relPath: '',
        treeUri: treeUri,
        label: label,
      );

  bool get isMedia => mode == 'media';

  /// 自定义 MediaStore 子目录名(拼到 DCIM/ToLive/ 下),空名回落默认动图目录
  factory ExportDir.customMedia(String subDir) {
    final name = subDir.trim();
    final dir = name.isEmpty ? kPresetDirs.first.$2 : name;
    return ExportDir.media(relPath: '$_dcimRoot$dir', label: 'ToLive/$dir');
  }

  Map<String, dynamic> toJson() => {
        'mode': mode,
        'relPath': relPath,
        'treeUri': treeUri,
        'label': label,
      };

  factory ExportDir.fromJson(Map<String, dynamic> j) => ExportDir._(
        mode: j['mode'] as String? ?? 'media',
        relPath: j['relPath'] as String? ?? '',
        treeUri: j['treeUri'] as String? ?? '',
        label: j['label'] as String? ?? '',
      );
}

/// 目录设置持久化(单文件 JSON,与 RecordsStore 同目录)。
class DirSettingsStore {
  final File file;
  ExportDir _dir;

  DirSettingsStore._(this.file, this._dir);

  static Future<DirSettingsStore> open(File file) async {
    ExportDir dir = defaultExportDir();
    if (file.existsSync()) {
      try {
        final j = jsonDecode(file.readAsStringSync()) as Map<String, dynamic>;
        dir = ExportDir.fromJson(j);
      } catch (_) {
        // 损坏回落默认目录,不阻断导出
      }
    }
    return DirSettingsStore._(file, dir);
  }

  ExportDir get dir => _dir;

  Future<void> set(ExportDir dir) async {
    _dir = dir;
    file.parent.createSync(recursive: true);
    await file.writeAsString(jsonEncode(dir.toJson()));
  }
}
