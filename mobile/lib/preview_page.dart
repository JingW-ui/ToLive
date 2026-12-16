/// 素材预览页(v2「先看后导」):点素材卡片进预览,播放确认后一键导出动图。
/// video_player(Android 端 = ExoPlayer,本地文件硬解);相机内未下载文件 v1 不做在线播放。
library;

import 'dart:async';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:video_player/video_player.dart';

import 'models.dart';
import 'services/library_service.dart' show folderLabel;
import 'theme.dart';

class PreviewPage extends StatefulWidget {
  final MediaCard card;
  /// 点「导出动图」:先退出预览,再由素材库页接管导出流程(进度/提示都在那边)
  final VoidCallback onExport;
  const PreviewPage({super.key, required this.card, required this.onExport});

  @override
  State<PreviewPage> createState() => _PreviewPageState();
}

class _PreviewPageState extends State<PreviewPage> {
  VideoPlayerController? _ctrl;
  String? _error;

  @override
  void initState() {
    super.initState();
    unawaited(_open());
  }

  Future<void> _open() async {
    final c = VideoPlayerController.file(File(widget.card.path));
    try {
      await c.initialize();
    } catch (_) {
      c.dispose();
      if (mounted) {
        setState(() => _error = '无法播放:该视频编码可能不被本机支持');
      }
      return;
    }
    if (!mounted) {
      c.dispose();
      return;
    }
    // 进度文本随播放刷新(VideoProgressIndicator 自己监听,时间文本要手动刷)
    c.addListener(_onTick);
    setState(() => _ctrl = c);
    await c.play();
  }

  void _onTick() {
    if (mounted) setState(() {});
  }

  @override
  void dispose() {
    _ctrl?.removeListener(_onTick);
    _ctrl?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final m = widget.card;
    final ctrl = _ctrl;
    return Scaffold(
      backgroundColor: kBg,
      appBar: AppBar(
        title: Text(
          m.filename,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: const TextStyle(fontSize: 14),
        ),
      ),
      body: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(
            child: Center(
              child: _error != null
                  ? Padding(
                      padding: const EdgeInsets.all(24),
                      child: Text(
                        _error!,
                        textAlign: TextAlign.center,
                        style: const TextStyle(color: kMutedFg, fontSize: 13),
                      ),
                    )
                  : ctrl == null || !ctrl.value.isInitialized
                      ? const CircularProgressIndicator(color: kSecondary)
                      : AspectRatio(
                          aspectRatio: ctrl.value.aspectRatio > 0
                              ? ctrl.value.aspectRatio
                              : 16 / 9,
                          child: VideoPlayer(ctrl),
                        ),
            ),
          ),
          if (ctrl != null && ctrl.value.isInitialized) _controls(ctrl),
          _bottomBar(m),
        ],
      ),
    );
  }

  Widget _controls(VideoPlayerController ctrl) {
    return Container(
      color: kPanel,
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
      child: Row(
        children: [
          IconButton(
            onPressed: () => setState(() {
              ctrl.value.isPlaying ? ctrl.pause() : ctrl.play();
            }),
            icon: Icon(
              ctrl.value.isPlaying ? Icons.pause : Icons.play_arrow,
              color: kFg,
            ),
          ),
          Text(
            '${fmtDuration(ctrl.value.position.inMilliseconds / 1000)}'
            ' / ${fmtDuration(ctrl.value.duration.inMilliseconds / 1000)}',
            style: const TextStyle(
              color: kMutedFg,
              fontSize: 11,
              fontFeatures: [FontFeature.tabularFigures()],
            ),
          ),
          const SizedBox(width: 8),
          Expanded(
            child: VideoProgressIndicator(
              ctrl,
              allowScrubbing: true,
              colors: const VideoProgressColors(
                playedColor: kFg,
                bufferedColor: kSecondary,
                backgroundColor: Color(0x33FFFFFF),
              ),
              padding: const EdgeInsets.symmetric(vertical: 10),
            ),
          ),
        ],
      ),
    );
  }

  Widget _bottomBar(MediaCard m) {
    return Container(
      color: kPanel,
      padding: const EdgeInsets.fromLTRB(14, 10, 14, 14),
      child: SafeArea(
        top: false,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              '${m.sizeLabel} · ${m.durLabel} · ${m.dateLabel} · ${folderLabel(m.bucket)}',
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(color: kMutedFg, fontSize: 11),
            ),
            const SizedBox(height: 10),
            FilledButton.icon(
              onPressed: () {
                Navigator.of(context).pop();
                widget.onExport();
              },
              style: FilledButton.styleFrom(
                backgroundColor: kFg,
                foregroundColor: kBg,
                minimumSize: const Size.fromHeight(46),
                shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
              ),
              icon: const Icon(Icons.movie_creation_outlined),
              label: const Text('导出动图', style: TextStyle(fontWeight: FontWeight.w600)),
            ),
          ],
        ),
      ),
    );
  }
}
