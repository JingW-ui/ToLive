/// ToLive 移动版 —— vivo S15 上把 DJI 素材快速导出为动态照片。
/// 素材库 v2:分源页签(相机素材/内部素材)+ 目录筛选 + 排序 + 先看后导(预览页)。
/// 相机素材页签直连显示相机内文件(D35):轻点即后台拉取 → 预览 → 导出,无手动导入步骤。
/// 相机直连走有线 MTP;无线 BLE 功能已移除(D35,可从 ref/osmosis 恢复)。
/// 视觉对齐桌面端(近单色暗色系、16:9 封面卡、时长角标、mono 数字)。
library;

import 'dart:async';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart' show PlatformException;
import 'package:path_provider/path_provider.dart';
import 'package:permission_handler/permission_handler.dart';

import 'core/quick_pick.dart';
import 'models.dart';
import 'preview_page.dart';
import 'services/dir_settings.dart';
import 'services/export_service.dart';
import 'scan_page.dart';
import 'services/library_service.dart';
import 'services/media_channel.dart';
import 'services/records_store.dart';
import 'services/usb_channel.dart';
import 'services/usb_controller.dart';
import 'theme.dart';

void main() {
  runApp(const ToLiveApp());
}

class ToLiveApp extends StatelessWidget {
  const ToLiveApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'ToLive',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        brightness: Brightness.dark,
        scaffoldBackgroundColor: kBg,
        colorScheme: const ColorScheme.dark(
          surface: kBg,
          primary: kFg,
          secondary: kSecondary,
        ),
        appBarTheme: const AppBarTheme(
          backgroundColor: kBg,
          elevation: 0,
          scrolledUnderElevation: 0,
          centerTitle: false,
          titleTextStyle: TextStyle(
            color: kFg,
            fontSize: 16,
            fontWeight: FontWeight.w600,
          ),
        ),
        navigationBarTheme: NavigationBarThemeData(
          backgroundColor: kPanel,
          indicatorColor: kSecondary,
          iconTheme: WidgetStateProperty.all(const IconThemeData(color: kFg)),
          labelTextStyle: WidgetStateProperty.all(
            const TextStyle(color: kFg, fontSize: 11),
          ),
        ),
        dividerTheme: const DividerThemeData(color: kBorder, thickness: 1),
      ),
      home: const HomePage(),
    );
  }
}

class HomePage extends StatefulWidget {
  const HomePage({super.key});
  @override
  State<HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<HomePage> {
  Directory? _support;
  ExportService? _export;
  RecordsStore? _records;
  DirSettingsStore? _dirStore;

  int _tab = 0;

  @override
  void initState() {
    super.initState();
    // 有线连接生命周期全局单例:素材库相机页签与相机页共享(轮询/权限/MTP 会话只有一份)
    UsbController.instance.start();
    unawaited(_init());
  }

  Future<void> _init() async {
    final dir = await getApplicationSupportDirectory();
    final records = RecordsStore(
      File('${dir.path}${Platform.pathSeparator}records.jsonl'),
    );
    final dirStore = await DirSettingsStore.open(
      File('${dir.path}${Platform.pathSeparator}export_dir.json'),
    );
    if (!mounted) return;
    setState(() {
      _support = dir;
      _records = records;
      _dirStore = dirStore;
      _export = ExportService(records);
    });
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      body: IndexedStack(
        index: _tab,
        children: [
          _support == null || _dirStore == null
              ? const SizedBox.shrink()
              : LibraryPage(
                  supportDir: _support!,
                  exportService: _export!,
                  dirStore: _dirStore!,
                  visible: _tab == 0,
                  onGoCamera: () => setState(() => _tab = 1),
                ),
          const CameraPage(),
          _records == null
              ? const SizedBox.shrink()
              : RecordsPage(records: _records!, visible: _tab == 2),
        ],
      ),
      bottomNavigationBar: NavigationBar(
        selectedIndex: _tab,
        onDestinationSelected: (i) => setState(() => _tab = i),
        destinations: const [
          NavigationDestination(icon: Icon(Icons.movie_outlined), selectedIcon: Icon(Icons.movie), label: '素材库'),
          NavigationDestination(icon: Icon(Icons.camera_alt_outlined), selectedIcon: Icon(Icons.camera_alt), label: '相机'),
          NavigationDestination(icon: Icon(Icons.history_outlined), selectedIcon: Icon(Icons.history), label: '记录'),
        ],
      ),
    );
  }
}

// ================= 素材库 v2 =================

class LibraryPage extends StatefulWidget {
  final Directory supportDir;
  final ExportService exportService;
  final DirSettingsStore dirStore;
  /// IndexedStack 常驻子树:切回本页时重扫(相机刚导入的内容才会上屏)
  final bool visible;
  /// 相机素材页签「去连接」入口
  final VoidCallback onGoCamera;
  const LibraryPage({
    super.key,
    required this.supportDir,
    required this.exportService,
    required this.dirStore,
    required this.visible,
    required this.onGoCamera,
  });

  @override
  State<LibraryPage> createState() => _LibraryPageState();
}

class _LibraryPageState extends State<LibraryPage> {
  final _library = LibraryService();
  List<MediaCard> _cards = [];
  final Set<String> _selected = {};
  bool _scanning = false;
  bool _exporting = false;
  ExportProgress? _progress;
  String? _err;

  // v2 分源/筛选/排序
  int _source = 0; // 0 相机素材(默认) / 1 内部素材
  String _folder = '全部';
  SortMode _sort = SortMode.recent;

  // 相机内文件拉取中的句柄(卡片转圈)
  final Set<int> _fetching = {};
  // 相机内文件多选(批量拉取);内部素材多选沿用 _selected(批量导出)
  final Set<int> _camSelected = {};
  // 已触发过补扫的挂载目录(避免 build 中重复触发 rescan)
  String? _mountedDirSeen;

  @override
  void initState() {
    super.initState();
    unawaited(_rescan());
  }

  @override
  void didUpdateWidget(covariant LibraryPage old) {
    super.didUpdateWidget(old);
    if (widget.visible && !old.visible && !_scanning) {
      unawaited(_rescan());
    }
  }

  Future<void> _rescan() async {
    setState(() {
      _scanning = true;
      _err = null;
    });
    // Android 13+:无 READ_MEDIA_VIDEO 时 MediaStore 只回自己写入的行(实机踩坑)
    final st = await Permission.videos.request();
    if (st.isDenied) {
      setState(() {
        _err = '需要「照片和视频」权限才能扫描素材库';
        _scanning = false;
      });
      return;
    }
    try {
      final cards = await _library.scan();
      if (!mounted) return;
      setState(() {
        _cards = cards;
        // 当前目录筛选在新数据里不存在时退回「全部」
        if (!_chips().any((c) => c.$1 == _folder)) {
          _folder = '全部';
        }
      });
      // 后台补封面(D27):网格先上屏,海报就绪就地替换。
      // 大库(千级)逐张 setState 会拖垮滚动 —— 攒批 500ms 刷一次(D32)。
      var dirty = false;
      final flush = Timer.periodic(const Duration(milliseconds: 500), (_) {
        if (dirty && mounted) {
          dirty = false;
          setState(() {});
        }
      });
      unawaited(_library.genPosters(cards, widget.supportDir, onReady: (m, p) {
        dirty = true;
      }).then((n) {
        flush.cancel();
        if (mounted) {
          setState(() {});
          if (n > 0) {
            ScaffoldMessenger.of(context).showSnackBar(
              SnackBar(content: Text('封面已补齐 $n 张'), backgroundColor: kPanel),
            );
          }
        }
      }));
    } catch (e) {
      if (mounted) setState(() => _err = e.toString());
    }
    if (mounted) {
      setState(() => _scanning = false);
    }
  }

  List<(String, int)> _chips() => folderChips(_internalCards);

  /// 内部素材 = 手机主存储上的视频;相机素材 = 相机存储卷上的视频(D38)
  List<MediaCard> get _internalCards =>
      _cards.where((m) => m.volume == kPrimaryVolume).toList();

  List<MediaCard> get _cameraLocalCards =>
      _cards.where((m) => m.volume != kPrimaryVolume).toList();

  List<MediaCard> _visible() {
    final base = _internalCards
        .where((m) => _folder == '全部' || folderLabel(m.bucket) == _folder)
        .toList();
    sortCards(base, _sort);
    return base;
  }

  List<UsbFile> _cameraFiles() {
    final snap = UsbController.instance.state.value;
    return snap.phase == UsbPhase.connected ? snap.files : const <UsbFile>[];
  }

  /// 全选/取消全选(作用范围 = 当前页签当前展示的素材)
  void _toggleSelectAll() {
    if (_source == 0) {
      final camLocal = _cameraLocalCards;
      if (camLocal.isNotEmpty) {
        // 挂载的相机存储:全选 = 批量导出(与内部素材同语义)
        final allSel = camLocal.every((m) => _selected.contains(m.path));
        setState(() {
          if (allSel) {
            _selected.removeAll(camLocal.map((m) => m.path));
          } else {
            _selected.addAll(camLocal.map((m) => m.path));
          }
        });
      } else {
        final files = _cameraFiles();
        final allSel = files.isNotEmpty && files.every((f) => _camSelected.contains(f.handle));
        setState(() {
          if (allSel) {
            _camSelected.clear();
          } else {
            _camSelected.addAll(files.map((f) => f.handle));
          }
        });
      }
    } else {
      final list = _visible();
      final allSel = list.isNotEmpty && list.every((m) => _selected.contains(m.path));
      setState(() {
        if (allSel) {
          _selected.removeAll(list.map((m) => m.path));
        } else {
          _selected.addAll(list.map((m) => m.path));
        }
      });
    }
  }

  /// 批量拉取选中的相机内文件(逐个入库,卡片转圈)
  Future<void> _pullSelectedCamera() async {
    final files = _cameraFiles().where((f) => _camSelected.contains(f.handle)).toList();
    if (files.isEmpty) return;
    var ok = 0;
    for (final f in files) {
      if (!mounted) return;
      setState(() => _fetching.add(f.handle));
      try {
        await UsbController.instance.fetch(f);
        ok++;
      } catch (e) {
        final msg = e is PlatformException ? (e.message ?? e.code) : e.toString();
        if (mounted) {
          ScaffoldMessenger.of(context).showSnackBar(SnackBar(
            backgroundColor: kPanel,
            content: Text('拉取失败 ${f.name}:$msg'),
          ));
        }
      }
      if (mounted) setState(() => _fetching.remove(f.handle));
    }
    await _rescan();
    if (mounted) {
      setState(() => _camSelected.clear());
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(
        backgroundColor: kPanel,
        content: Text('已拉取 $ok/${files.length} 个到手机相册 DCIM/ToLive/原片'),
      ));
    }
  }

  Future<void> _doExport(List<MediaCard> selection) async {
    if (_exporting || selection.isEmpty) return;
    // 导出前确认/更换落库目录(相册子目录 / 自定义 / SAF 其他目录)
    final dir = await _pickExportDir();
    if (dir == null) return;
    setState(() {
      _exporting = true;
      _progress = const ExportProgress(done: 0, total: 0, filename: '', phase: '');
    });
    try {
      final ok = await widget.exportService.exportAll(
        selection,
        // v1 固定桌面端出厂参数:W=3.0 Δ=0.6 固定3张 跳黑+寻清晰(PRD §6.1)
        const QuickParams(),
        dir,
        (p) {
          if (mounted) setState(() => _progress = p);
        },
      );
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(
          backgroundColor: kPanel,
          content: Text('导出完成:成功 $ok · 已写入 ${dir.label}'),
        ));
      }
      setState(() => _selected.clear());
      unawaited(_rescan()); // 新成品落到 ToLive/动图,进「相机素材」页签
    } catch (e, st) {
      debugPrint('导出失败:$e $st');
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(
          backgroundColor: kPanel,
          content: Text('导出失败:$e'),
        ));
      }
    }
    if (mounted) {
      setState(() {
        _exporting = false;
        _progress = null;
      });
    }
  }

  /// 弹目录选择面板:相册子目录(预设/自定义)或 SAF 其他目录。返回 null = 用户取消。
  Future<ExportDir?> _pickExportDir() async {
    final current = widget.dirStore.dir;
    ExportDir? picked;

    bool sameAsCurrent(ExportDir d) =>
        d.mode == current.mode &&
        (d.isMedia ? d.relPath == current.relPath : d.treeUri == current.treeUri);

    await showModalBottomSheet<void>(
      context: context,
      backgroundColor: kPanel,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(14)),
      ),
      builder: (ctx) => SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            const Padding(
              padding: EdgeInsets.fromLTRB(16, 14, 16, 4),
              child: Align(
                alignment: Alignment.centerLeft,
                child: Text('导出到',
                    style: TextStyle(
                        color: kFg, fontSize: 14, fontWeight: FontWeight.w600)),
              ),
            ),
            for (final (label, sub) in kPresetDirs)
              ListTile(
                dense: true,
                onTap: () {
                  picked = ExportDir.media(
                      relPath: 'DCIM/ToLive/$sub', label: label);
                  Navigator.of(ctx).pop();
                },
                leading: SizedBox(
                  width: 22,
                  child: sameAsCurrent(ExportDir.media(relPath: 'DCIM/ToLive/$sub'))
                      ? const Icon(Icons.check, color: kFg, size: 18)
                      : null,
                ),
                title: Text(label,
                    style: TextStyle(
                        color: kFg, fontSize: 13,
                        fontWeight: sameAsCurrent(
                                ExportDir.media(relPath: 'DCIM/ToLive/$sub'))
                            ? FontWeight.w600
                            : FontWeight.w400)),
                subtitle: Text('DCIM/ToLive/$sub',
                    style: const TextStyle(color: kMutedFg, fontSize: 11)),
              ),
            ListTile(
              dense: true,
              leading: const SizedBox(width: 22),
              title: const Text('自定义相册子目录',
                  style: TextStyle(color: kFg, fontSize: 13)),
              onTap: () => _askCustomDir(ctx, (dir) {
                picked = dir;
                Navigator.of(ctx).pop();
              }),
            ),
            ListTile(
              dense: true,
              leading: const SizedBox(width: 22),
              title: const Text('浏览其他目录…',
                  style: TextStyle(color: kFg, fontSize: 13)),
              subtitle: const Text('SAF 授权目录,相册可能扫不到',
                  style: TextStyle(color: kMutedFg, fontSize: 11)),
              onTap: () async {
                final r = await MediaChannel.pickExportDir();
                if (r == null || !ctx.mounted) return;
                picked = ExportDir.saf(
                  treeUri: r['treeUri']!.toString(),
                  label: r['label']?.toString() ?? '其他目录',
                );
                Navigator.of(ctx).pop();
              },
            ),
            const SizedBox(height: 8),
          ],
        ),
      ),
    );
    if (picked == null) return null;
    await widget.dirStore.set(picked!);
    return picked;
  }

  Future<void> _askCustomDir(
      BuildContext ctx, ValueChanged<ExportDir> onPick) async {
    final ctrl = TextEditingController();
    final ok = await showDialog<bool>(
      context: ctx,
      builder: (dctx) => AlertDialog(
        backgroundColor: kPanel,
        title: const Text('子目录名', style: TextStyle(color: kFg, fontSize: 15)),
        content: TextField(
          controller: ctrl,
          autofocus: true,
          style: const TextStyle(color: kFg),
          decoration: const InputDecoration(
            hintText: '如 动图2 / 旅行',
            hintStyle: TextStyle(color: kMutedFg),
          ),
        ),
        actions: [
          TextButton(
              onPressed: () => Navigator.pop(dctx, false),
              child: const Text('取消', style: TextStyle(color: kMutedFg))),
          TextButton(
              onPressed: () => Navigator.pop(dctx, true),
              child: const Text('确定', style: TextStyle(color: kFg))),
        ],
      ),
    );
    if (ok == true) onPick(ExportDir.customMedia(ctrl.text));
  }

  void _showSortSheet() {
    final mode = _sort;
    showModalBottomSheet<void>(
      context: context,
      backgroundColor: kPanel,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(14)),
      ),
      builder: (ctx) => SafeArea(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            const Padding(
              padding: EdgeInsets.fromLTRB(16, 14, 16, 4),
              child: Align(
                alignment: Alignment.centerLeft,
                child: Text('排序方式',
                    style: TextStyle(color: kFg, fontSize: 14, fontWeight: FontWeight.w600)),
              ),
            ),
            for (final m in SortMode.values)
              ListTile(
                dense: true,
                onTap: () {
                  Navigator.pop(ctx);
                  setState(() => _sort = m);
                },
                leading: SizedBox(
                  width: 22,
                  child: mode == m
                      ? const Icon(Icons.check, color: kFg, size: 18)
                      : null,
                ),
                title: Text(
                  m.label,
                  style: TextStyle(color: mode == m ? kFg : kMutedFg, fontSize: 13),
                ),
              ),
            const SizedBox(height: 8),
          ],
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: const Text('素材库'),
        actions: [
          IconButton(
            onPressed: () => Navigator.push(
              context,
              MaterialPageRoute(builder: (_) => const ScanPage()),
            ),
            icon: const Icon(Icons.computer),
            tooltip: '电脑连接(PC 发送到相册)',
          ),
          IconButton(
            onPressed: _toggleSelectAll,
            icon: const Icon(Icons.checklist),
            tooltip: '全选/取消全选',
          ),
          IconButton(
            onPressed: _showSortSheet,
            icon: const Icon(Icons.sort),
            tooltip: '排序:${_sort.label}',
          ),
          IconButton(
            onPressed: () async {
              final messenger = ScaffoldMessenger.of(context);
              final d = await _pickExportDir();
              if (!mounted || d == null) return;
              messenger.showSnackBar(SnackBar(
                backgroundColor: kPanel,
                content: Text('导出目录:${d.label}'),
              ));
            },
            icon: const Icon(Icons.folder_outlined),
            tooltip: '导出目录',
          ),
          IconButton(onPressed: _scanning ? null : _rescan, icon: const Icon(Icons.refresh)),
        ],
      ),
      floatingActionButton: _buildFab(),
      body: Column(
        children: [
          // 分源页签(对齐桌面版分段控件视觉)
          Padding(
            padding: const EdgeInsets.fromLTRB(12, 8, 12, 6),
            child: SizedBox(
              height: 36,
              child: SegmentedButton<int>(
                segments: const [
                  ButtonSegment(value: 0, label: Text('相机素材')),
                  ButtonSegment(value: 1, label: Text('内部素材')),
                ],
                selected: {_source},
                onSelectionChanged: (s) =>
                    setState(() {
                      _source = s.first;
                      _folder = '全部';
                      _selected.clear();
                      _camSelected.clear();
                    }),
                showSelectedIcon: false,
                style: ButtonStyle(
                  visualDensity: VisualDensity.compact,
                  backgroundColor: WidgetStateProperty.resolveWith((states) =>
                      states.contains(WidgetState.selected) ? kSecondary : Colors.transparent),
                  foregroundColor: WidgetStateProperty.resolveWith((states) =>
                      states.contains(WidgetState.selected) ? kFg : kMutedFg),
                  side: WidgetStateProperty.all(const BorderSide(color: kBorder)),
                  shape: WidgetStateProperty.all(
                    RoundedRectangleBorder(borderRadius: BorderRadius.circular(8)),
                  ),
                ),
              ),
            ),
          ),
          Container(
            height: 30,
            padding: const EdgeInsets.symmetric(horizontal: 14),
            alignment: Alignment.centerLeft,
            child: Text(
              _progress != null
                  ? '${_progress!.phase == 'analyze' ? '解析' : _progress!.phase == 'export' ? '导出' : '整理'} '
                      '${_progress!.done}/${_progress!.total} · ${_progress!.filename}'
                  : _scanning
                      ? '整理素材库…'
                      : _selected.isNotEmpty || _camSelected.isNotEmpty
                      ? '已选 ${_selected.length + _camSelected.length} 个'
                      : '轻点预览 · 长按多选 · 右上角可全选',
              style: const TextStyle(
                  color: kMutedFg, fontSize: 12, fontFeatures: [FontFeature.tabularFigures()]),
            ),
          ),
          Divider(color: kBorder, height: 1),
          Expanded(child: _buildBody()),
        ],
      ),
    );
  }

  /// FAB:导出中整个按钮就是进度条(左→右填充, D38);否则按页签给批量动作
  Widget? _buildFab() {
    if (_exporting) {
      final p = _progress;
      final frac = (p == null || p.total == 0) ? 0.0 : (p.done / p.total).clamp(0.0, 1.0);
      return FloatingActionButton.extended(
        onPressed: null,
        backgroundColor: kFg,
        foregroundColor: kBg,
        label: SizedBox(
          width: 200,
          height: 26,
          child: Stack(
            children: [
              Positioned.fill(
                child: Align(
                  alignment: Alignment.centerLeft,
                  child: FractionallySizedBox(
                    alignment: Alignment.centerLeft,
                    widthFactor: frac,
                    heightFactor: 1,
                    child: Container(color: kSecondary.withValues(alpha: 0.75)),
                  ),
                ),
              ),
              Center(
                child: Text(
                  '导出中 ${p?.done ?? 0}/${p?.total ?? 0}',
                  style: const TextStyle(fontWeight: FontWeight.w600),
                ),
              ),
            ],
          ),
        ),
      );
    }
    if (_selected.isNotEmpty) {
      // 相机存储素材与内部素材选中后都是批量导出
      return FloatingActionButton.extended(
        onPressed: () => _doExport(_cards.where((m) => _selected.contains(m.path)).toList()),
        backgroundColor: kFg,
        foregroundColor: kBg,
        icon: const Icon(Icons.movie_creation_outlined),
        label: Text(
          '导出动图 (${_selected.length})',
          style: const TextStyle(fontWeight: FontWeight.w600),
        ),
      );
    }
    if (_source == 0) {
      if (_camSelected.isEmpty) return null;
      return FloatingActionButton.extended(
        onPressed: _pullSelectedCamera,
        backgroundColor: kFg,
        foregroundColor: kBg,
        icon: const Icon(Icons.download),
        label: Text(
          '拉取所选 (${_camSelected.length})',
          style: const TextStyle(fontWeight: FontWeight.w600),
        ),
      );
    }
    return FloatingActionButton.extended(
      onPressed: null,
      backgroundColor: kFg,
      foregroundColor: kBg,
      icon: const Icon(Icons.movie_creation_outlined),
      label: const Text(
        '导出动图',
        style: TextStyle(fontWeight: FontWeight.w600),
      ),
    );
  }

  Widget _buildBody() {
    if (_err != null) {
      return Center(
        child: Text('扫描失败:$_err', style: const TextStyle(color: kMutedFg, fontSize: 13)),
      );
    }
    if (_scanning && _cards.isEmpty) {
      return const Center(child: CircularProgressIndicator(color: kSecondary));
    }
    final list = _visible();
    if (_source == 1) {
      return CustomScrollView(
        slivers: [
          SliverToBoxAdapter(child: _chipsRow()),
          SliverToBoxAdapter(
            child: Padding(
              padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
              child: Text(
                '共 ${list.length} 个视频',
                style: const TextStyle(
                  color: kMutedFg,
                  fontSize: 12,
                  fontFeatures: [FontFeature.tabularFigures()],
                ),
              ),
            ),
          ),
          if (list.isEmpty)
            const SliverToBoxAdapter(
              child: Padding(
                padding: EdgeInsets.symmetric(vertical: 48),
                child: Center(
                  child: Text('手机里没有其他视频',
                      style: TextStyle(color: kMutedFg, fontSize: 13)),
                ),
              ),
            )
          else
            SliverPadding(
              padding: const EdgeInsets.fromLTRB(12, 8, 12, 96),
              sliver: _localGrid(list),
            ),
        ],
      );
    }
    // 相机素材页签:相机存储挂载的素材直读直导(D38);未挂载且 MTP 会话在线时显示相机内清单
    return ListenableBuilder(
      listenable: UsbController.instance.state,
      builder: (context, _) {
        final snap = UsbController.instance.state.value;
        final camLocal = _cameraLocalCards;
        if (snap.mountedDir != null && _mountedDirSeen != snap.mountedDir && !_scanning) {
          _mountedDirSeen = snap.mountedDir;
          unawaited(_rescan());
        }
        final files = _cameraFiles();
        return CustomScrollView(
          slivers: [
            SliverToBoxAdapter(
              child: Padding(
                padding: const EdgeInsets.fromLTRB(12, 4, 12, 0),
                child: _usbCard(snap),
              ),
            ),
            if (camLocal.isNotEmpty) ...[
              SliverToBoxAdapter(
                child: _sectionHeader('相机存储 ${camLocal.length}', null, null),
              ),
              SliverPadding(
                padding: const EdgeInsets.fromLTRB(12, 8, 12, 96),
                sliver: _localGrid(camLocal),
              ),
            ] else if (snap.mountedDir != null) ...[
              SliverToBoxAdapter(
                child: Padding(
                  padding: const EdgeInsets.symmetric(vertical: 24),
                  child: Center(
                    child: Text(
                      _scanning ? '正在读取相机存储…' : '相机存储里没有 MP4 视频',
                      style: const TextStyle(color: kMutedFg, fontSize: 13),
                    ),
                  ),
                ),
              ),
            ] else if (snap.phase == UsbPhase.connected) ...[
              SliverToBoxAdapter(
                child: _sectionHeader(
                  '相机内 ${files.length}',
                  files.isEmpty ? null : '全部拉取',
                  files.isEmpty ? null : () => _importAllCamera(files),
                ),
              ),
              if (files.isNotEmpty)
                SliverPadding(
                  padding: const EdgeInsets.fromLTRB(12, 8, 12, 96),
                  sliver: SliverGrid(
                    gridDelegate: _gridDelegate,
                    delegate: SliverChildBuilderDelegate(
                      (context, i) => _cameraFileCard(files[i]),
                      childCount: files.length,
                    ),
                  ),
                ),
              if (files.isEmpty)
                const SliverToBoxAdapter(
                  child: Padding(
                    padding: EdgeInsets.symmetric(vertical: 24),
                    child: Center(
                      child: Text('相机内没有 MP4 视频',
                          style: TextStyle(color: kMutedFg, fontSize: 13)),
                    ),
                  ),
                ),
            ] else
              const SliverToBoxAdapter(
                child: Padding(
                  padding: EdgeInsets.symmetric(vertical: 32),
                  child: Center(
                    child: Text('连接相机后,相机内的素材会显示在这里',
                        textAlign: TextAlign.center,
                        style: TextStyle(color: kMutedFg, fontSize: 13)),
                  ),
                ),
              ),
          ],
        );
      },
    );
  }

  SliverGrid _localGrid(List<MediaCard> list) {
    return SliverGrid(
      gridDelegate: _gridDelegate,
      delegate: SliverChildBuilderDelegate(
        (context, i) => _card(list[i], list, i),
        childCount: list.length,
      ),
    );
  }

  static const _gridDelegate = SliverGridDelegateWithMaxCrossAxisExtent(
    maxCrossAxisExtent: 190, // 对齐桌面版 150px 密度 + 手机端可读下限
    mainAxisSpacing: 8,
    crossAxisSpacing: 8,
    childAspectRatio: 180 / 156, // 16:9 封面 + 文件名/元数据两行
  );

  Widget _sectionHeader(String title, String? actionLabel, VoidCallback? onAction) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 0),
      child: Row(
        children: [
          Expanded(
            child: Text(
              title,
              style: const TextStyle(
                color: kMutedFg,
                fontSize: 12,
                fontFeatures: [FontFeature.tabularFigures()],
              ),
            ),
          ),
          if (actionLabel != null)
            TextButton(
              onPressed: onAction,
              child: Text(actionLabel, style: const TextStyle(color: kFg, fontSize: 12)),
            ),
        ],
      ),
    );
  }

  /// 相机页签顶部的有线连接状态卡(只读展示,诊断详情在相机页)
  Widget _usbCard(UsbSnapshot snap) {
    final camLocal = _cameraLocalCards;
    final (icon, title, sub) = switch (snap) {
      _ when snap.mountedDir != null => (
          Icons.usb,
          '${snap.deviceName} · 已连接(存储挂载)',
          '相机 SD 卡已挂载,${camLocal.isEmpty ? '素材读取中' : '${camLocal.length} 个素材'}可直接预览导出',
        ),
      _ when snap.phase == UsbPhase.connected => (
          Icons.usb,
          '${snap.deviceName} · 有线已连接',
          '相机内 ${snap.files.length} 个视频 · 轻点直接预览导出',
        ),
      _ when snap.phase == UsbPhase.found =>
        (Icons.usb_outlined, '已发现 ${snap.deviceName}', '请在系统弹窗中允许 USB 访问'),
      _ when snap.phase == UsbPhase.connecting =>
        (Icons.usb_outlined, '已发现 ${snap.deviceName}', '正在建立 MTP 会话…'),
      _ when snap.phase == UsbPhase.denied => (
          Icons.warning_amber_outlined,
          'USB 权限未授予',
          snap.error ?? '重新插拔数据线再试',
        ),
      _ when snap.phase == UsbPhase.error =>
        (Icons.warning_amber_outlined, '连接失败', snap.error ?? ''),
      _ => (Icons.usb_off, '未连接相机', '数据线连接相机(开机),vivo 需开启 OTG'),
    };
    return Container(
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: kPanel,
        borderRadius: BorderRadius.circular(8),
        border: Border.all(color: kBorder),
      ),
      child: Row(
        children: [
          Icon(icon, color: snap.phase == UsbPhase.connected || snap.mountedDir != null ? kFg : kMutedFg),
          const SizedBox(width: 10),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(title,
                    style: const TextStyle(color: kFg, fontSize: 13, fontWeight: FontWeight.w600)),
                if (sub.isNotEmpty)
                  Padding(
                    padding: const EdgeInsets.only(top: 2),
                    child: Text(sub, style: const TextStyle(color: kMutedFg, fontSize: 11)),
                  ),
              ],
            ),
          ),
          snap.phase == UsbPhase.connected || snap.mountedDir != null
              ? TextButton(
                  onPressed: widget.onGoCamera,
                  child: const Text('诊断', style: TextStyle(color: kFg, fontSize: 12)),
                )
              : snap.phase == UsbPhase.found || snap.phase == UsbPhase.connecting
                  ? const SizedBox(
                      width: 14,
                      height: 14,
                      child: CircularProgressIndicator(strokeWidth: 2, color: kMutedFg))
                  : TextButton(
                      onPressed: widget.onGoCamera,
                      child: const Text('去连接', style: TextStyle(color: kFg, fontSize: 12)),
                    ),
        ],
      ),
    );
  }

  /// 相机内文件卡:轻点 → 后台拉取到手机相册 → 直接进预览(无手动导入步骤);
  /// 多选态下轻点/长按切换选中,配合右上角全选与 FAB 批量拉取
  Widget _cameraFileCard(UsbFile f) {
    final fetching = _fetching.contains(f.handle);
    final selected = _camSelected.contains(f.handle);
    return GestureDetector(
      onTap: fetching
          ? null
          : () {
              if (_camSelected.isNotEmpty) {
                setState(() {
                  selected ? _camSelected.remove(f.handle) : _camSelected.add(f.handle);
                });
              } else {
                _openCameraFile(f);
              }
            },
      onLongPress: () => setState(() {
        selected ? _camSelected.remove(f.handle) : _camSelected.add(f.handle);
      }),
      child: Container(
        decoration: BoxDecoration(
          color: kPanel,
          borderRadius: BorderRadius.circular(8),
          border: Border.all(color: selected ? kFg : kBorder, width: selected ? 1.5 : 1),
        ),
        clipBehavior: Clip.antiAlias,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Expanded(
              child: Stack(
                fit: StackFit.expand,
                children: [
                  Container(
                    color: kSecondary,
                    child: Center(
                      child: Icon(Icons.movie_outlined,
                          size: 34, color: kFg.withValues(alpha: 0.32)),
                    ),
                  ),
                  Positioned(
                    left: 6,
                    top: 6,
                    child: Container(
                      padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 1),
                      decoration: BoxDecoration(
                        color: Colors.black.withValues(alpha: 0.62),
                        borderRadius: BorderRadius.circular(3),
                      ),
                      child: const Text(
                        '相机内',
                        style: TextStyle(color: kMutedFg, fontSize: 9),
                      ),
                    ),
                  ),
                  if (selected)
                    const Positioned(
                      right: 6,
                      top: 6,
                      child: Icon(Icons.check_circle, size: 18, color: kFg),
                    ),
                  if (fetching)
                    Container(
                      color: Colors.black.withValues(alpha: 0.45),
                      child: const Center(
                        child: SizedBox(
                          width: 22,
                          height: 22,
                          child: CircularProgressIndicator(strokeWidth: 2, color: kFg),
                        ),
                      ),
                    ),
                ],
              ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(8, 5, 8, 3),
              child: Text(
                f.name,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(color: kFg, fontSize: 11),
              ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(8, 0, 8, 7),
              child: Text(
                '${f.sizeLabel} · ${fmtDateSec(f.mtime)}',
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(
                  color: kMutedFg,
                  fontSize: 10,
                  fontFeatures: [FontFeature.tabularFigures()],
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }

  /// 拉取相机内文件到手机相册,成功后直接进预览页(导出按钮在预览里)
  Future<void> _openCameraFile(UsbFile f) async {
    setState(() => _fetching.add(f.handle));
    try {
      final localPath = await UsbController.instance.fetch(f);
      await _rescan();
      MediaCard? card;
      for (final m in _cards) {
        if (m.path == localPath) {
          card = m;
          break;
        }
      }
      if (!mounted) return;
      final c = card;
      if (c == null) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(
          backgroundColor: kPanel,
          content: Text('${f.name} 已入相册,稍后在「手机上」区域可见'),
        ));
        return;
      }
      await Navigator.of(context).push(MaterialPageRoute(
        builder: (_) => PreviewPage(
          cards: [c],
          initialIndex: 0,
          onExport: (card) => _doExport([card]),
        ),
      ));
    } catch (e) {
      final msg = e is PlatformException ? (e.message ?? e.code) : e.toString();
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(
          backgroundColor: kPanel,
          content: Text('拉取失败:$msg'),
        ));
      }
    } finally {
      if (mounted) setState(() => _fetching.remove(f.handle));
    }
  }

  Future<void> _importAllCamera(List<UsbFile> files) async {
    try {
      final ok = await UsbController.instance.fetchAll(files);
      await _rescan();
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(
          backgroundColor: kPanel,
          content: Text('批量导入完成:$ok/${files.length} 已入相册'),
        ));
      }
    } catch (e) {
      final msg = e is PlatformException ? (e.message ?? e.code) : e.toString();
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(
          backgroundColor: kPanel,
          content: Text('批量导入失败:$msg'),
        ));
      }
    }
  }

  Widget _chipsRow() {
    final chips = _chips();
    return SizedBox(
      height: 38,
      child: ListView.separated(
        scrollDirection: Axis.horizontal,
        padding: const EdgeInsets.symmetric(horizontal: 12),
        itemCount: chips.length,
        separatorBuilder: (_, __) => const SizedBox(width: 8),
        itemBuilder: (_, i) {
          final (label, n) = chips[i];
          final sel = _folder == label;
          return GestureDetector(
            onTap: () => setState(() => _folder = label),
            child: Container(
              padding: const EdgeInsets.symmetric(horizontal: 12),
              alignment: Alignment.center,
              decoration: BoxDecoration(
                color: sel ? kSecondary : kPanel,
                borderRadius: BorderRadius.circular(8),
                border: Border.all(color: sel ? kFg : kBorder),
              ),
              child: Text(
                '$label $n',
                style: TextStyle(
                  color: sel ? kFg : kMutedFg,
                  fontSize: 12,
                  fontFeatures: const [FontFeature.tabularFigures()],
                ),
              ),
            ),
          );
        },
      ),
    );
  }

  Widget _card(MediaCard m, List<MediaCard> list, int index) {
    final selected = _selected.contains(m.path);
    return GestureDetector(
      // v2「先看后导」:轻点进预览(左右滑动切换相邻素材),长按进多选;多选态下轻点切换选中
      onTap: () {
        if (_selected.isNotEmpty) {
          setState(() {
            selected ? _selected.remove(m.path) : _selected.add(m.path);
          });
        } else {
          Navigator.of(context).push(MaterialPageRoute(
            builder: (_) => PreviewPage(
              cards: list,
              initialIndex: index,
              onExport: (card) => _doExport([card]),
            ),
          ));
        }
      },
      onLongPress: () => setState(() {
        selected ? _selected.remove(m.path) : _selected.add(m.path);
      }),
      child: Container(
        decoration: BoxDecoration(
          color: kPanel,
          borderRadius: BorderRadius.circular(8),
          border: Border.all(color: selected ? kFg : kBorder, width: selected ? 1.5 : 1),
        ),
        clipBehavior: Clip.antiAlias,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Expanded(
              child: Stack(
                fit: StackFit.expand,
                children: [
                  Container(
                    color: kSecondary,
                    child: m.poster.isEmpty
                        ? Center(
                            child: Icon(Icons.play_arrow_rounded,
                                size: 34, color: kFg.withValues(alpha: 0.32)),
                          )
                        : Image.file(
                            File(m.poster),
                            fit: BoxFit.cover,
                            gaplessPlayback: true,
                            // 卡片显示宽 ≤190 逻辑像素:按 400px 解码,缩 ImageCache
                            // 单张体积 ~325KB,千级素材滚动不抖(D32)
                            cacheWidth: 400,
                            filterQuality: FilterQuality.medium,
                            errorBuilder: (_, __, ___) => Icon(Icons.play_arrow_rounded,
                                size: 34, color: kFg.withValues(alpha: 0.32)),
                          ),
                  ),
                  Positioned(
                    right: 4,
                    bottom: 4,
                    child: Container(
                      padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 1),
                      decoration: BoxDecoration(
                        color: Colors.black.withValues(alpha: 0.62),
                        borderRadius: BorderRadius.circular(3),
                      ),
                      child: Text(
                        m.durLabel,
                        style: const TextStyle(
                          color: kFg,
                          fontSize: 10,
                          fontFeatures: [FontFeature.tabularFigures()],
                        ),
                      ),
                    ),
                  ),
                  if (selected)
                    const Positioned(
                      right: 6,
                      top: 6,
                      child: Icon(Icons.check_circle, size: 18, color: kFg),
                    ),
                ],
              ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(8, 5, 8, 3),
              child: Text(
                m.filename,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(color: kFg, fontSize: 11),
              ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(8, 0, 8, 7),
              child: Text(
                '${m.sizeLabel} · ${m.dateLabel}',
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(
                  color: kMutedFg,
                  fontSize: 10,
                  fontFeatures: [FontFeature.tabularFigures()],
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

// ================= 相机直连(有线 MTP,诊断页) =================
// 相机内文件直接显示在素材库「相机素材」页签(D35);本页只做连接状态与排障诊断。

class CameraPage extends StatefulWidget {
  const CameraPage({super.key});
  @override
  State<CameraPage> createState() => _CameraPageState();
}

class _CameraPageState extends State<CameraPage> {
  @override
  void initState() {
    super.initState();
    UsbController.instance.start();
  }

  String _g(int bytes) =>
      bytes >= 1 << 30 ? '${(bytes / (1 << 30)).round()}G' : '${(bytes / (1 << 20)).round()}M';

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: const Text('相机直连')),
      body: ListView(
        padding: const EdgeInsets.fromLTRB(14, 14, 14, 96),
        children: [
          Container(
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              color: kPanel,
              borderRadius: BorderRadius.circular(8),
              border: Border.all(color: kBorder),
            ),
            child: const Text(
              '有线直连(MTP):数据线连接相机与手机——相机开机,vivo 需在「设置 → 其他网络与连接」开启 OTG。'
              '相机内素材直接显示在素材库「相机素材」页签,轻点即可预览与导出动图。相机全程只读。',
              style: TextStyle(color: kMutedFg, fontSize: 12, height: 1.6),
            ),
          ),
          const SizedBox(height: 12),
          ListenableBuilder(
            listenable: Listenable.merge([
              UsbController.instance.state,
              UsbController.instance.logs,
            ]),
            builder: (context, _) {
              final snap = UsbController.instance.state.value;
              final logLines = UsbController.instance.logs.value;
              return Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  _statusCard(snap),
                  if (snap.phase == UsbPhase.connected && snap.storages.isNotEmpty)
                    Padding(
                      padding: const EdgeInsets.only(top: 10),
                      child: Text(
                        snap.storages
                            .map((s) => '${s.description} 余${_g(s.freeSpace)}/${_g(s.maxCapacity)}')
                            .join(' · '),
                        style: const TextStyle(color: kMutedFg, fontSize: 11),
                      ),
                    ),
                  if (snap.error != null && snap.phase != UsbPhase.connected)
                    Padding(
                      padding: const EdgeInsets.only(top: 10),
                      child: Text(snap.error!,
                          style: const TextStyle(color: kMutedFg, fontSize: 12)),
                    ),
                  if (logLines.isNotEmpty)
                    Container(
                      width: double.infinity,
                      margin: const EdgeInsets.only(top: 10),
                      padding: const EdgeInsets.all(10),
                      decoration: BoxDecoration(
                        color: kPanel,
                        borderRadius: BorderRadius.circular(8),
                        border: Border.all(color: kBorder),
                      ),
                      child: Text(
                        logLines.join('\n'),
                        style: const TextStyle(
                            color: kMutedFg,
                            fontSize: 10,
                            height: 1.5,
                            fontFeatures: [FontFeature.tabularFigures()]),
                      ),
                    ),
                ],
              );
            },
          ),
        ],
      ),
    );
  }

  Widget _statusCard(UsbSnapshot snap) {
    final (icon, title, sub) = switch (snap.phase) {
      UsbPhase.connected => (
          Icons.usb,
          '${snap.deviceName} · 有线已连接',
          '相机内 ${snap.files.length} 个视频',
        ),
      UsbPhase.found => (Icons.usb_outlined, '已发现 ${snap.deviceName}', '请在系统弹窗中允许 USB 访问'),
      UsbPhase.connecting => (Icons.usb_outlined, '已发现 ${snap.deviceName}', '正在建立 MTP 会话…'),
      UsbPhase.denied => (Icons.warning_amber_outlined, 'USB 权限未授予', '重新插拔数据线,或到系统设置里允许'),
      UsbPhase.error => (Icons.warning_amber_outlined, '连接失败', snap.error ?? ''),
      _ => (Icons.usb_off, '未检测到相机', '插上数据线(相机开机)后自动检测'),
    };
    return Container(
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: kPanel,
        borderRadius: BorderRadius.circular(8),
        border: Border.all(color: kBorder),
      ),
      child: Row(
        children: [
          Icon(icon, color: snap.phase == UsbPhase.connected ? kFg : kMutedFg),
          const SizedBox(width: 10),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(title,
                    style: const TextStyle(color: kFg, fontSize: 13, fontWeight: FontWeight.w600)),
                if (sub.isNotEmpty)
                  Padding(
                    padding: const EdgeInsets.only(top: 2),
                    child: Text(sub, style: const TextStyle(color: kMutedFg, fontSize: 11)),
                  ),
              ],
            ),
          ),
          if (snap.phase != UsbPhase.connected)
            snap.phase == UsbPhase.found || snap.phase == UsbPhase.connecting
                ? const SizedBox(
                    width: 14,
                    height: 14,
                    child: CircularProgressIndicator(strokeWidth: 2, color: kMutedFg))
                : TextButton(
                    onPressed: () => UsbController.instance.retry(),
                    child: const Text('重试', style: TextStyle(color: kFg, fontSize: 12)),
                  ),
        ],
      ),
    );
  }
}

// ================= 导出记录 =================

class RecordsPage extends StatefulWidget {
  final RecordsStore records;
  /// 当前是否可见(IndexedStack 常驻子树,切到本页时重载)
  final bool visible;
  const RecordsPage({super.key, required this.records, required this.visible});
  @override
  State<RecordsPage> createState() => _RecordsPageState();
}

class _RecordsPageState extends State<RecordsPage> {
  List<ExportRow>? _rows;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  @override
  void didUpdateWidget(covariant RecordsPage old) {
    super.didUpdateWidget(old);
    if (widget.visible && !old.visible) {
      unawaited(_load());
    }
  }

  Future<void> _load() async {
    final rows = await widget.records.loadAll();
    if (mounted) setState(() => _rows = rows);
  }

  @override
  Widget build(BuildContext context) {
    final rows = _rows;
    return Scaffold(
      appBar: AppBar(title: const Text('导出记录')),
      body: rows == null
          ? const Center(child: CircularProgressIndicator(color: kSecondary))
          : rows.isEmpty
              ? const Center(
                  child: Text('还没有导出记录——去素材库选几段素材吧',
                      style: TextStyle(color: kMutedFg, fontSize: 13)),
                )
              : ListView.separated(
                  padding: const EdgeInsets.all(12),
                  itemCount: rows.length,
                  separatorBuilder: (_, __) => Divider(color: kBorder, height: 1),
                  itemBuilder: (context, i) {
                    final r = rows[i];
                    return ListTile(
                      dense: true,
                      contentPadding: const EdgeInsets.symmetric(horizontal: 4),
                      leading: const Icon(Icons.check_circle_outline, color: kFg, size: 18),
                      title: Text(r.baseName,
                          style: const TextStyle(color: kFg, fontSize: 13),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis),
                      subtitle: Text(
                        'JPEG+MP4 · ${r.dirLabel.isEmpty ? "相册" : r.dirLabel}',
                        style: const TextStyle(color: kMutedFg, fontSize: 11),
                      ),
                    );
                  },
                ),
    );
  }
}
