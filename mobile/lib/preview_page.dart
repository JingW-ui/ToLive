/// 素材预览页(v2「先看后导」):点素材卡片进预览,左右滑动切换相邻视频,
/// 支持横屏/全屏播放,进度条可拖拉,确认后一键导出动图。
/// video_player(Android 端 = ExoPlayer,本地文件硬解)。
library;

import 'dart:async';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart'
    show SystemChrome, SystemUiMode, DeviceOrientation;
import 'package:video_player/video_player.dart';

import 'models.dart';
import 'services/library_service.dart' show folderLabel;
import 'theme.dart';

class PreviewPage extends StatefulWidget {
  /// 当前展示的整组素材(左右滑动在组内切换)
  final List<MediaCard> cards;
  /// 初始下标
  final int initialIndex;

  /// 点「导出动图」:先退出预览,再由素材库页接管导出流程(进度/提示都在那边)
  final void Function(MediaCard card) onExport;

  const PreviewPage({
    super.key,
    required this.cards,
    this.initialIndex = 0,
    required this.onExport,
  });

  @override
  State<PreviewPage> createState() => _PreviewPageState();
}

class _PreviewPageState extends State<PreviewPage> {
  late final PageController _pageController;
  late int _index;
  bool _fullscreen = false;

  @override
  void initState() {
    super.initState();
    _index = widget.initialIndex.clamp(0, widget.cards.length - 1);
    _pageController = PageController(initialPage: _index);
    // 预览页允许跟随系统旋转;离开本页在 dispose 恢复竖屏
    SystemChrome.setPreferredOrientations([
      DeviceOrientation.portraitUp,
      DeviceOrientation.landscapeLeft,
      DeviceOrientation.landscapeRight,
    ]);
  }

  @override
  void dispose() {
    _pageController.dispose();
    SystemChrome.setPreferredOrientations([DeviceOrientation.portraitUp]);
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
    super.dispose();
  }

  void _toggleFullscreen() {
    setState(() => _fullscreen = !_fullscreen);
    if (_fullscreen) {
      SystemChrome.setPreferredOrientations([
        DeviceOrientation.landscapeLeft,
        DeviceOrientation.landscapeRight,
      ]);
      SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky);
    } else {
      SystemChrome.setPreferredOrientations([
        DeviceOrientation.portraitUp,
        DeviceOrientation.landscapeLeft,
        DeviceOrientation.landscapeRight,
      ]);
      SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
    }
  }

  @override
  Widget build(BuildContext context) {
    final landscape =
        MediaQuery.orientationOf(context) == Orientation.landscape;
    final hideChrome = _fullscreen || landscape;
    return Scaffold(
      backgroundColor: kBg,
      appBar: hideChrome
          ? null
          : AppBar(
              title: Text(
                widget.cards.isEmpty ? '' : widget.cards[_index].filename,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(fontSize: 14),
              ),
              actions: [
                IconButton(
                  onPressed: _toggleFullscreen,
                  icon: const Icon(Icons.fullscreen),
                  tooltip: '全屏播放',
                ),
              ],
            ),
      body: PageView.builder(
        controller: _pageController,
        itemCount: widget.cards.length,
        onPageChanged: (i) => setState(() => _index = i),
        // 滑动到相邻页时保留其播放器状态,避免来回滑动反复初始化
        allowImplicitScrolling: true,
        itemBuilder: (_, i) => _PlayerPane(
          key: ValueKey(widget.cards[i].path),
          card: widget.cards[i],
          fullscreen: _fullscreen,
          landscape: landscape,
          onToggleFullscreen: _toggleFullscreen,
          onExport: () => widget.onExport(widget.cards[i]),
        ),
      ),
    );
  }
}

/// 单视频播放面板:控制器自管,进度条拖动缓冲,竖屏/横屏两种布局。
class _PlayerPane extends StatefulWidget {
  final MediaCard card;
  final bool fullscreen;
  final bool landscape;
  final VoidCallback onToggleFullscreen;
  final VoidCallback onExport;

  const _PlayerPane({
    super.key,
    required this.card,
    required this.fullscreen,
    required this.landscape,
    required this.onToggleFullscreen,
    required this.onExport,
  });

  @override
  State<_PlayerPane> createState() => _PlayerPaneState();
}

class _PlayerPaneState extends State<_PlayerPane> {
  VideoPlayerController? _ctrl;
  String? _error;
  double? _dragMs;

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
  void didUpdateWidget(_PlayerPane old) {
    super.didUpdateWidget(old);
    // 切到别的卡片路径时重建控制器
    if (old.card.path != widget.card.path && _ctrl != null) {
      unawaited(() async {
        final oldCtrl = _ctrl!;
        oldCtrl.removeListener(_onTick);
        oldCtrl.dispose();
        _ctrl = null;
        if (mounted) setState(() {});
        await _open();
      }());
    }
  }

  @override
  Widget build(BuildContext context) {
    final m = widget.card;
    final ctrl = _ctrl;
    if (widget.landscape) {
      return _landscapeLayout(ctrl);
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Expanded(child: _videoArea(ctrl)),
        if (ctrl != null && ctrl.value.isInitialized) _controls(ctrl),
        _bottomBar(m),
      ],
    );
  }

  Widget _videoArea(VideoPlayerController? ctrl) {
    return Center(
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
    );
  }

  /// 横屏:视频铺满,控制条半透明叠加在底部。
  Widget _landscapeLayout(VideoPlayerController? ctrl) {
    return Stack(
      fit: StackFit.expand,
      children: [
        ColoredBox(color: kBg, child: _videoArea(ctrl)),
        Positioned(
          left: 0,
          right: 0,
          bottom: 0,
          child: Container(
            color: Colors.black.withValues(alpha: 0.55),
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
            child: ctrl != null && ctrl.value.isInitialized
                ? _controls(ctrl, dense: true)
                : const SizedBox(height: 44),
          ),
        ),
      ],
    );
  }

  Widget _controls(VideoPlayerController ctrl, {bool dense = false}) {
    final durMs = ctrl.value.duration.inMilliseconds.toDouble();
    final rawMs = _dragMs ?? ctrl.value.position.inMilliseconds.toDouble();
    final posMs = rawMs.clamp(0, durMs == 0 ? 1 : durMs).toDouble();
    return Row(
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
          '${fmtDuration(posMs / 1000)} / ${fmtDuration(durMs / 1000)}',
          style: const TextStyle(
            color: kMutedFg,
            fontSize: 11,
            fontFeatures: [FontFeature.tabularFigures()],
          ),
        ),
        Expanded(
          child: SliderTheme(
            data: SliderThemeData(
              trackHeight: 2,
              thumbShape: const RoundSliderThumbShape(enabledThumbRadius: 7),
              overlayShape: const RoundSliderOverlayShape(overlayRadius: 14),
              activeTrackColor: kFg,
              inactiveTrackColor: kSecondary,
              thumbColor: kFg,
            ),
            child: Slider(
              min: 0,
              max: durMs == 0 ? 1 : durMs,
              value: posMs,
              onChangeStart: (v) => _dragMs = v,
              onChanged: (v) => setState(() => _dragMs = v),
              onChangeEnd: (v) {
                ctrl.seekTo(Duration(milliseconds: v.round()));
                _dragMs = null;
              },
            ),
          ),
        ),
        IconButton(
          onPressed: widget.onToggleFullscreen,
          icon: Icon(
            widget.fullscreen ? Icons.fullscreen_exit : Icons.fullscreen,
            color: kFg,
          ),
          tooltip: widget.fullscreen ? '退出全屏' : '全屏播放',
        ),
        if (dense)
          IconButton(
            onPressed: widget.onExport,
            icon: const Icon(Icons.movie_creation_outlined, color: kFg),
            tooltip: '导出动图',
          ),
      ],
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
              onPressed: widget.onExport,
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
