/// 有线连接生命周期单例(D35):素材库「相机素材」页签与相机页共享同一份连接状态。
/// 此前两页各自 detect/open,素材库直连相机文件后必须收敛 —— MTP 会话全局只能有一个。
library;

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart' show PlatformException;

import 'usb_channel.dart';

enum UsbPhase { idle, none, found, denied, connecting, connected, error }

class UsbSnapshot {
  final UsbPhase phase;
  final String deviceName;
  final String desc;
  final List<UsbStorage> storages;
  final List<UsbFile> files;
  final String? error;
  /// 相机存储挂载根目录(MSC 模式,D38);非空即视为已连接,素材经 MediaStore 直读
  final String? mountedDir;
  const UsbSnapshot({
    this.phase = UsbPhase.idle,
    this.deviceName = '',
    this.desc = '',
    this.storages = const [],
    this.files = const [],
    this.error,
    this.mountedDir,
  });
}

class UsbController {
  UsbController._();
  static final instance = UsbController._();

  final state = ValueNotifier<UsbSnapshot>(const UsbSnapshot());
  /// 连接排障日志(最近 8 行),相机页展示
  final logs = ValueNotifier<List<String>>(<String>[]);

  Timer? _poll;
  bool _busy = false;
  bool _permAsked = false;
  bool _started = false;
  DateTime _lastProbe = DateTime.fromMillisecondsSinceEpoch(0);

  void start() {
    if (_started) return;
    _started = true;
    UsbChannel.onEvent(_onEvent);
    unawaited(_connectFlow());
    _poll = Timer.periodic(const Duration(seconds: 3), (_) {
      if (!_busy && state.value.phase != UsbPhase.connected) {
        unawaited(_connectFlow(auto: true));
      }
    });
  }

  /// 生产环境不调用(单例随进程常驻);测试 teardown 里停轮询避免挂起计时器
  void stop() {
    _poll?.cancel();
    _poll = null;
    _started = false;
  }

  Future<void> retry() => _connectFlow();

  void _pushLog(String s) {
    final list = [...logs.value, s];
    if (list.length > 30) list.removeRange(0, list.length - 30);
    logs.value = list;
  }

  void _set(UsbSnapshot snap) => state.value = snap;

  void _onEvent(Map<String, dynamic> e) {
    switch (e['type']) {
      case 'detached':
        _permAsked = false;
        _set(const UsbSnapshot(phase: UsbPhase.none, error: '相机已断开——重新插线后自动重连'));
        _pushLog('USB 断开');
      case 'importProgress':
        // 批量进度由调用方监听 state 之外的 UsbChannel 事件即可,这里只记日志
        final ok = e['ok'] == true;
        _pushLog('${e['name']}:${ok == true ? '导入完成' : '导入失败'}');
    }
  }

  /// 检测 → USB 权限 → MTP 会话 → 枚举。auto=true 表示轮询触发:
  /// 权限已被拒过一次就不再弹窗(等用户点重试)。
  Future<void> _connectFlow({bool auto = false}) async {
    if (_busy) return;
    _busy = true;
    try {
      final info = await UsbChannel.detect();
      // 挂载的相机存储(MSC 模式)优先:挂载即连接,无需 USB 权限/MTP 会话(D38)
      if (info != null && info.mountedDir != null) {
        final name = info.name.isEmpty ? '相机' : info.name;
        if (state.value.phase != UsbPhase.connected || state.value.mountedDir == null) {
          _pushLog('相机存储已挂载:${info.mountedDir}');
        }
        _set(UsbSnapshot(
          phase: UsbPhase.connected,
          deviceName: name,
          mountedDir: info.mountedDir,
        ));
        return;
      }
      if (info == null || !info.found) {
        final hadPhase = state.value.phase != UsbPhase.none;
        if (hadPhase) {
          _set(const UsbSnapshot(phase: UsbPhase.none));
        }
        return;
      }
      final name = info.name.isEmpty ? 'DJI 相机' : info.name;
      if (!info.hasPermission) {
        if (auto && _permAsked) {
          _set(UsbSnapshot(
            phase: UsbPhase.denied,
            deviceName: name,
            desc: info.desc,
            error: 'USB 权限未授予——重新插拔数据线再试',
          ));
          return;
        }
        _permAsked = true;
        _set(UsbSnapshot(phase: UsbPhase.found, deviceName: name, desc: info.desc));
        _pushLog('发现 $name,请求 USB 访问权限…');
        final ok = await UsbChannel.requestPermission();
        if (!ok) {
          _set(UsbSnapshot(
            phase: UsbPhase.denied,
            deviceName: name,
            desc: info.desc,
            error: 'USB 权限未授予——重新插拔数据线再试',
          ));
          return;
        }
        _pushLog('USB 权限已授予');
      }
      _set(UsbSnapshot(phase: UsbPhase.connecting, deviceName: name, desc: info.desc));
      _pushLog('建立 MTP 会话…');
      final opened = await UsbChannel.open();
      _pushLog('存储:${opened.storages.map((s) => s.description).join(' / ')}');
      final files = await UsbChannel.listFiles();
      _pushLog('枚举完成:${files.length} 个 MP4');
      _set(UsbSnapshot(
        phase: UsbPhase.connected,
        deviceName: opened.name.isEmpty ? name : opened.name,
        storages: opened.storages,
        files: files,
      ));
    } catch (e) {
      final msg = e is PlatformException ? (e.message ?? e.code) : e.toString();
      // MTP 不通时自动探测 USB 直连路径(存储卷挂载/网络接口/DUML),结果进日志(D36)。
      // 限频 30s:轮询每 3s 重试连接,探测不能跟着刷。
      final now = DateTime.now();
      if (now.difference(_lastProbe).inSeconds >= 30) {
        _lastProbe = now;
        try {
          for (final line in await UsbChannel.probe()) {
            _pushLog(line);
          }
        } catch (pe) {
          _pushLog('USB 探测失败:$pe');
        }
      }
      _set(UsbSnapshot(phase: UsbPhase.error, deviceName: state.value.deviceName, error: msg));
      _pushLog('连接失败:$msg');
    } finally {
      _busy = false;
    }
  }

  /// 拉取单个相机文件到手机相册(DCIM/ToLive/原片),返回落库后的本地路径
  Future<String> fetch(UsbFile f) async {
    final r = await UsbChannel.import(f);
    _pushLog('导入完成:${f.name}');
    return r.path;
  }

  /// 批量导入,返回成功个数
  Future<int> fetchAll(List<UsbFile> files) => UsbChannel.importAll(files);
}
