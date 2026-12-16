/// 局域网接收(D39):连 PC 端「发送手机」的 ws 服务,按清单顺序收
/// jpg+mp4 成对字节,收齐一对即落库进相册(DCIM/ToLive/动图)并回 pair-done。
/// 配对信息(ip/port/token)在首次连接成功后持久化,下次一键重连免扫码。
///
/// 协议与 PC 端 src-tauri/src/lan.rs 严格对齐:
/// C→S hello{token,device} → S→C welcome{pc}
/// S→C send-start{job,files:[{id,name,kind,size}]} → C→S ready
/// S→C 二进制块(512KB,顺序 = 清单顺序,每对先 jpg 后 mp4)
/// 每对收齐 → C→S pair-done{status:"saved"|"skip"|"err"}
/// S→C send-done{ok,skip,failed}
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:path_provider/path_provider.dart';

import 'lan_channel.dart';

enum LanPhase { idle, connecting, connected, receiving, error }

class LanRxState {
  final LanPhase phase;
  final String pcName;
  final int done;
  final int total;
  final String current;
  final String? error;
  final String? lastResult;
  const LanRxState({
    this.phase = LanPhase.idle,
    this.pcName = '',
    this.done = 0,
    this.total = 0,
    this.current = '',
    this.error,
    this.lastResult,
  });

  LanRxState copyWith({
    LanPhase? phase,
    String? pcName,
    int? done,
    int? total,
    String? current,
    String? error,
    String? lastResult,
    bool clearError = false,
    bool clearResult = false,
  }) {
    return LanRxState(
      phase: phase ?? this.phase,
      pcName: pcName ?? this.pcName,
      done: done ?? this.done,
      total: total ?? this.total,
      current: current ?? this.current,
      error: clearError ? null : (error ?? this.error),
      lastResult: clearResult ? null : (lastResult ?? this.lastResult),
    );
  }
}

class _FileMeta {
  final String name;
  final String kind;
  final int size;
  const _FileMeta(this.name, this.kind, this.size);
}

/// QR 配对码:tolive://lan?token=..&port=..&ips=a,b
class LanQr {
  final String token;
  final int port;
  final List<String> ips;
  const LanQr(this.token, this.port, this.ips);

  static LanQr? parse(String payload) {
    final u = Uri.tryParse(payload.trim());
    if (u == null || u.scheme != 'tolive' || u.host != 'lan') return null;
    final token = u.queryParameters['token'];
    final port = int.tryParse(u.queryParameters['port'] ?? '');
    final ips = (u.queryParameters['ips'] ?? '')
        .split(',')
        .map((s) => s.trim())
        .where((s) => s.isNotEmpty)
        .toList();
    if (token == null || token.isEmpty || port == null || port <= 0 || ips.isEmpty) {
      return null;
    }
    return LanQr(token, port, ips);
  }
}

class LanReceiver {
  LanReceiver._();
  static final instance = LanReceiver._();

  /// Android 模拟器访问宿主的标准回环地址(真机不存在,仅模拟器可达)
  static const String _emulatorHost = '10.0.2.2';

  /// 候选 IP:给定列表去重保序;Android 平台末尾追加模拟器宿主回环。
  /// 真机上该地址不可达会在 connect 超时后自然跳过,不影响主候选。
  List<String> _candidates(List<String> ips) {
    final out = <String>[];
    for (final ip in ips) {
      if (ip.isNotEmpty && !out.contains(ip)) out.add(ip);
    }
    if (Platform.isAndroid && !out.contains(_emulatorHost)) {
      out.add(_emulatorHost);
    }
    return out;
  }

  final state = ValueNotifier<LanRxState>(const LanRxState());

  WebSocket? _ws;
  StreamSubscription<dynamic>? _sub;
  bool _busy = false;

  // 待确认的配对信息(welcome 到达即持久化,错 token 不落盘)
  String? _pendingIp;
  int? _pendingPort;
  String? _pendingToken;
  List<String>? _pendingIps;

  // 传输中状态
  List<_FileMeta> _files = const [];
  int _fileIdx = 0;
  int _bytes = 0;
  IOSink? _sink;
  String? _curPath;
  String? _prevPath;
  Directory? _tmpRoot;

  Future<void> connectFromQr(String payload) async {
    final q = LanQr.parse(payload);
    if (q == null) {
      _set(const LanRxState(phase: LanPhase.error, error: '不是 ToLive 配对码'));
      return;
    }
    // 多候选 IP 逐个试连(多网卡/虚拟网卡场景),全部失败才报错
    Object? lastErr;
    for (final ip in _candidates(q.ips)) {
      try {
        await connect(ip, q.port, q.token, q);
        return;
      } catch (e) {
        lastErr = e;
      }
    }
    _set(LanRxState(phase: LanPhase.error, error: '连不上电脑:$lastErr'));
  }

  Future<void> connect(String ip, int port, String token, [LanQr? q]) async {
    if (_busy) return;
    _busy = true;
    _set(const LanRxState(phase: LanPhase.connecting));
    try {
      final ws = await WebSocket.connect('ws://$ip:$port/ws')
          .timeout(const Duration(seconds: 4));
      _ws = ws;
      ws.add(jsonEncode({
        'type': 'hello',
        'token': token,
        'device': '手机',
      }));
      _sub = ws.listen(
        (dynamic data) {
          if (data is String) {
            unawaited(_onControl(data));
          } else if (data is List<int>) {
            unawaited(_onChunk(data));
          }
        },
        onDone: () => _onDown('电脑已断开'),
        onError: (Object e) => _onDown('连接出错:$e'),
        cancelOnError: true,
      );
      // welcome 到达才真正落盘配对信息(见 _onControl)
      _pendingIp = ip;
      _pendingPort = port;
      _pendingToken = token;
      _pendingIps = q?.ips;
    } catch (e) {
      _busy = false;
      // 状态必须退出 connecting,否则 UI 卡死在「连接中…」无法重试(D39 真机联调踩坑)
      _set(LanRxState(phase: LanPhase.error, error: '连不上电脑:$e'));
      rethrow;
    }
  }

  /// 主动断开(用户点断开/退出页面)
  void disconnect() {
    _teardown();
    _set(const LanRxState(phase: LanPhase.idle, lastResult: '已断开连接'));
  }

  /// 打开页面即自动重连上次配对的电脑(免扫码;配对了多个候选 IP 时逐个试)。
  /// 无配对记忆时静默不动;全部失败则停在 error 态,手动输入已回填可重试。
  Future<void> autoConnect() async {
    if (_busy) return;
    final p = await loadPairing();
    final portS = p['port'];
    final token = p['token'];
    final ipsRaw = p['ips'] ?? p['ip'];
    if (portS == null || token == null || token.isEmpty) return;
    final port = int.tryParse(portS);
    if (port == null || port <= 0 || ipsRaw == null || ipsRaw.isEmpty) return;
    final ips = ipsRaw.split(',').map((s) => s.trim()).where((s) => s.isNotEmpty).toList();
    for (final ip in _candidates(ips)) {
      try {
        await connect(ip, port, token);
        return;
      } catch (_) {
        // connect() 内部已置 error 态;继续试下一个候选 IP
      }
    }
  }

  // ---------- 协议 ----------

  Future<void> _onControl(String raw) async {
    Map<String, dynamic> m;
    try {
      m = jsonDecode(raw) as Map<String, dynamic>;
    } catch (_) {
      return;
    }
    switch (m['type']) {
      case 'welcome':
        _set(state.value.copyWith(
          phase: LanPhase.connected,
          pcName: m['pc']?.toString() ?? '电脑',
          clearError: true,
        ));
        final ip = _pendingIp;
        final port = _pendingPort;
        final token = _pendingToken;
        if (ip != null && port != null && token != null) {
          await _savePairing(ip, port, token, _pendingIps);
        }
        _pendingIp = null;
        _pendingPort = null;
        _pendingToken = null;
        _pendingIps = null;
      case 'send-start':
        await _onSendStart(m);
      case 'send-done':
        final ok = (m['ok'] as num?)?.toInt() ?? 0;
        final skip = (m['skip'] as num?)?.toInt() ?? 0;
        final failed = (m['failed'] as List? ?? []).length;
        final sb = StringBuffer('任务完成:新入库 $ok');
        if (skip > 0) sb.write(' · 跳过 $skip');
        if (failed > 0) sb.write(' · 失败 $failed');
        _set(state.value.copyWith(
          phase: LanPhase.connected,
          lastResult: sb.toString(),
          current: '',
        ));
        await LanChannel.keepScreenOn(false);
        await _cleanupTmp();
      case 'kicked':
        _onDown('连接被新的设备顶掉');
      case 'error':
        _onDown(m['msg']?.toString() ?? '电脑拒绝连接');
    }
  }

  Future<void> _onSendStart(Map<String, dynamic> m) async {
    final files = (m['files'] as List? ?? [])
        .whereType<Map>()
        .map((f) => _FileMeta(
              (f['name'] ?? '').toString(),
              (f['kind'] ?? '').toString(),
              (f['size'] as num?)?.toInt() ?? 0,
            ))
        .toList();
    // 清单必须成对(jpg 前导)
    if (files.length < 2 ||
        files.length.isOdd ||
        files[0].kind != 'jpg' ||
        files[1].kind != 'mp4') {
      await _sendJson({'type': 'error', 'msg': '清单不成对'});
      _onDown('电脑发来的清单不成对');
      return;
    }
    _files = files;
    _fileIdx = 0;
    final dir = await getTemporaryDirectory();
    _tmpRoot = Directory('${dir.path}${Platform.pathSeparator}tolive_rx');
    await _tmpRoot!.create(recursive: true);
    _set(state.value.copyWith(
      phase: LanPhase.receiving,
      total: files.length ~/ 2,
      done: 0,
      current: files.first.name,
      clearError: true,
      clearResult: true,
    ));
    await LanChannel.keepScreenOn(true);
    _openCurrent();
    await _sendJson({'type': 'ready'});
  }

  Future<void> _onChunk(List<int> data) async {
    if (_fileIdx >= _files.length) return;
    final meta = _files[_fileIdx];
    final remaining = meta.size - _bytes;
    var take = data;
    if (take.length > remaining) {
      // 帧跨界(理论不发生):截断并把余量递归给下一个文件
      take = take.sublist(0, remaining);
      _sink?.add(take);
      _bytes += take.length;
      final rest = data.sublist(remaining);
      await _completeFile();
      await _onChunk(rest);
      return;
    }
    _sink?.add(take);
    _bytes += take.length;
    if (_bytes >= meta.size) {
      await _completeFile();
    }
  }

  Future<void> _completeFile() async {
    final sink = _sink;
    _sink = null;
    await sink?.flush();
    await sink?.close();
    _fileIdx++;
    _bytes = 0;
    // 收齐一对(第 2k 个文件完成)→ 落库
    if (_fileIdx.isEven && _fileIdx >= 2) {
      await _savePair(_files[_fileIdx - 2], _files[_fileIdx - 1]);
    }
    if (_fileIdx < _files.length) {
      _openCurrent();
      _set(state.value.copyWith(
        done: _fileIdx ~/ 2,
        current: _files[_fileIdx].name,
      ));
    } else {
      _set(state.value.copyWith(done: _files.length ~/ 2, current: ''));
    }
  }

  Future<void> _savePair(_FileMeta jpg, _FileMeta mp4) async {
    final coverP = _prevPath;
    final clipP = _curPath;
    if (coverP == null || clipP == null) {
      await _sendJson({'type': 'pair-done', 'status': 'err'});
      return;
    }
    final base = jpg.name.replaceAll(RegExp(r'\.jpe?g$', caseSensitive: false), '');
    var status = 'err';
    try {
      final r = await LanChannel.writePairChecked(coverP, clipP, base);
      status = (r['status'] ?? 'err').toString();
      if (status == 'saved') {
        File(coverP).deleteSync();
        File(clipP).deleteSync();
      }
    } catch (_) {
      status = 'err';
    }
    await _sendJson({'type': 'pair-done', 'status': status, 'base': base});
  }

  void _openCurrent() {
    _prevPath = _curPath;
    _curPath =
        '${_tmpRoot!.path}${Platform.pathSeparator}rx$_fileIdx.tmp';
    _sink = File(_curPath!).openWrite();
    _bytes = 0;
  }

  Future<void> _sendJson(Map<String, dynamic> m) async {
    try {
      _ws?.add(jsonEncode(m));
    } catch (_) {}
  }

  // ---------- 生命周期 ----------

  void _onDown(String msg) {
    final wasReceiving = state.value.phase == LanPhase.receiving;
    _teardown();
    // 任务已收尾后的断开(如电脑退出)保留结果文案,不让「电脑已断开」冲掉「任务完成」
    _set(LanRxState(
      phase: wasReceiving ? LanPhase.error : LanPhase.idle,
      pcName: state.value.pcName,
      error: wasReceiving ? msg : null,
      lastResult: state.value.lastResult,
    ));
    unawaited(LanChannel.keepScreenOn(false));
    unawaited(_cleanupTmp());
  }

  void _teardown() {
    _busy = false;
    unawaited(_sub?.cancel());
    _sub = null;
    try {
      _ws?.close();
    } catch (_) {}
    _ws = null;
    final sink = _sink;
    _sink = null;
    unawaited(sink?.close());
    _files = const [];
    _fileIdx = 0;
    _bytes = 0;
    _curPath = null;
    _prevPath = null;
    _pendingIp = null;
    _pendingPort = null;
    _pendingToken = null;
    _pendingIps = null;
  }

  Future<void> _cleanupTmp() async {
    final root = _tmpRoot;
    if (root == null) return;
    try {
      await for (final f in root.list()) {
        if (f is File) {
          try {
            await f.delete();
          } catch (_) {}
        }
      }
    } catch (_) {}
  }

  void _set(LanRxState s) => state.value = s;

  // ---------- 配对持久化 ----------

  static Future<String?> _pairingFile() async {
    final dir = await getApplicationSupportDirectory();
    return '${dir.path}${Platform.pathSeparator}lan_pair.json';
  }

  /// 已保存的配对(手机记忆):{ips/ip, port, token},重连免扫码用
  static Future<Map<String, String?>> loadPairing() async {
    try {
      final p = await _pairingFile();
      if (p == null || !File(p).existsSync()) return const {};
      final m = jsonDecode(File(p).readAsStringSync()) as Map<String, dynamic>;
      return {
        'ips': m['ips']?.toString(),
        'ip': m['ip']?.toString(),
        'port': m['port']?.toString(),
        'token': m['token']?.toString(),
      };
    } catch (_) {
      return const {};
    }
  }

  Future<void> _savePairing(String ip, int port, String token, List<String>? ips) async {
    try {
      final p = await _pairingFile();
      if (p == null) return;
      final list = <String>{ip, ...?ips}.toList();
      File(p).writeAsStringSync(jsonEncode({
        'ip': ip,
        if (list.length > 1) 'ips': list.join(','),
        'port': port,
        'token': token,
      }));
    } catch (_) {}
  }
}
