/// 快速导出管线:探测(平台灰度帧)→ pick → 每张切窗(关键帧流复制)+ 封面
/// → vivo 同名配对落库。进度口径与桌面版一致(analyze / export 两阶段)。
library;

import 'dart:io';

import 'package:path_provider/path_provider.dart';

import '../core/mp4_meta.dart';
import '../core/pixel_probe.dart';
import '../core/quick_pick.dart';
import '../core/rng.dart';
import '../core/vivo_pair.dart';
import '../models.dart';
import 'dir_settings.dart';
import 'media_channel.dart';
import 'records_store.dart';

/// 通道探针:每次采样一次抽帧往返(灰度图仅 64×36/160×90,解码开销可控;
/// 批量合帧优化留待真机性能实测后再做)。
class ChannelLumaProbe extends LumaProbe {
  final String path;
  ChannelLumaProbe(this.path);

  @override
  Future<double> meanLuma(double t, double span) async {
    final px = await MediaChannel.extractGray(path, t * 1000, w: 64, h: 36);
    return px == null ? 1.0 : meanLumaGray(px);
  }
}

class ChannelSharpProbe extends SharpnessProbe {
  final String path;
  ChannelSharpProbe(this.path);

  @override
  Future<double> laplacianVariance(double t) async {
    final px = await MediaChannel.extractGray(path, t * 1000, w: 160, h: 90);
    return px == null ? 0.0 : laplacianVarianceGray(px, 160, 90);
  }
}

class ExportService {
  final RecordsStore records;
  ExportService(this.records);

  /// 导出选中的素材,返回成功张数。onProgress 口径同桌面版。
  /// D38:3 路并发工人池(每素材独立任务,Kotlin 媒体池 4 线程承接),大幅缩短批量导出耗时。
  /// [dir]:落库目录(MediaStore 相对路径或 SAF 授权目录)。
  Future<int> exportAll(
    List<MediaCard> selected,
    QuickParams params,
    ExportDir dir,
    void Function(ExportProgress) onProgress,
  ) async {
    final support = await getApplicationSupportDirectory();
    final tmpRoot =
        Directory('${support.path}${Platform.pathSeparator}tmp');
    tmpRoot.createSync(recursive: true);
    // 张数只依赖时长与模式(D26):零探测预知总数
    final total = selected.fold<int>(
      0,
      (s, m) => s + clipletCount(params.mode, params.windowW, m.duration),
    );
    var done = 0;
    var ok = 0;
    var next = 0; // 工人共享任务游标(单 isolate 顺序取号,无锁)
    var tmpSeq = 0; // 临时产物唯一序号(并发下避免同名互踩)

    Future<void> worker() async {
      while (true) {
        final i = next++;
        if (i >= selected.length) return;
        final m = selected[i];
        // 时长以 mvhd 为准(MediaStore 的值可能取整)
        final t = mp4Duration(m.path) ?? m.duration;
        onProgress(ExportProgress(done: done, total: total, filename: m.filename, phase: 'analyze'));
        final luma = ChannelLumaProbe(m.path);
        final sharp = ChannelSharpProbe(m.path);
        final outcome = await pick(
          MediaInfo(t),
          params,
          XorShift64.defaultSeed(),
          Probes(luma: luma, sharpness: sharp),
        );
        final cliplets = switch (outcome) {
          SkippedTooShort() => <Cliplet>[],
          Picked(:final cliplets) => cliplets,
        };

        for (var i2 = 0; i2 < cliplets.length; i2++) {
          final c = cliplets[i2];
          final base = exportBaseName(m.filename, i2);
          onProgress(ExportProgress(
            done: done,
            total: total,
            filename: '$base.jpg / .mp4',
            phase: 'export',
          ));
          final coverP = '${tmpRoot.path}${Platform.pathSeparator}t${tmpSeq++}.jpg';
          final clipP = '${tmpRoot.path}${Platform.pathSeparator}t${tmpSeq++}.mp4';
          try {
            await MediaChannel.extractCover(m.path, c.centerT * 1000, coverP);
            await MediaChannel.cutWindow(
              m.path,
              c.startT * 1000,
              c.endT * 1000,
              clipP,
            );
            // D13:每对生成一个 28 字符 ID,封面 EOI 后追加凭据、视频末尾挂 uuid 盒,
            // 双端同 ID(与桌面端 tolive-mp::vivo 同构)。
            final id = livephotoId(DateTime.now().millisecondsSinceEpoch);
            File(coverP).writeAsBytesSync(
              composeVivoCover(File(coverP).readAsBytesSync(), id),
            );
            File(clipP).writeAsBytesSync(
              attachVivoUuidBox(File(clipP).readAsBytesSync(), id),
            );
            final r = await MediaChannel.writePairToDir(
              coverP,
              clipP,
              base,
              relPath: dir.isMedia ? dir.relPath : null,
              treeUri: dir.isMedia ? null : dir.treeUri,
            );
            final status = (r['status'] ?? 'saved').toString();
            if (status == 'skip') {
              // 同名同尺寸已存在:不重复记记录,不计成功张数(去重语义同接收侧)
            } else {
              final uris = (r['uris'] as List? ?? const []).cast<String>();
              await records.append(ExportRow(
                baseName: r['base']?.toString() ?? base,
                src: m.path,
                uris: uris,
                at: DateTime.now(),
                dirLabel: dir.label,
              ));
              ok++;
            }
          } finally {
            // 临时产物已进相册即删(失败则保留以便排查)
            try {
              File(coverP).deleteSync();
            } catch (_) {}
            try {
              File(clipP).deleteSync();
            } catch (_) {}
          }
          done++;
        }
      }
    }

    final nWorkers = selected.length.clamp(1, 3);
    await Future.wait([for (var w = 0; w < nWorkers; w++) worker()]);
    onProgress(ExportProgress(done: total, total: total, filename: '', phase: ''));
    return ok;
  }

  /// 导出基础名:<去扩展名素材名>_动图<N>。jpg/mp4 同名成对,vivo 相册靠它配实况。
  String exportBaseName(String filename, int index) {
    final stem = filename.replaceAll(RegExp(r'\.[^.]+$'), '');
    return '${stem}_动图${index + 1}';
  }
}
