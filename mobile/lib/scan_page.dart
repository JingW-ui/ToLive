/// 电脑连接页(D39):扫 PC 端「发送手机」页的配对码 → ws 连入 → 接收成品对
/// 直接写进相册 DCIM/ToLive/动图(vivo 同名配对即实况)。
/// 扫码用 mobile_scanner;模拟器/扫码不可用时提供手动输入兜底(同一入口也
/// 服务于 e2e:模拟器填 10.0.2.2 直连宿主机)。
library;

import 'package:flutter/material.dart';
import 'package:mobile_scanner/mobile_scanner.dart';
import 'package:permission_handler/permission_handler.dart';

import 'services/lan_receiver.dart';
import 'theme.dart';

class ScanPage extends StatefulWidget {
  const ScanPage({super.key});

  @override
  State<ScanPage> createState() => _ScanPageState();
}

class _ScanPageState extends State<ScanPage> {
  final LanReceiver _rx = LanReceiver.instance;
  bool _manual = false;
  bool _submitted = false; // 同一次连接尝试只触发一次,防连续帧重复 hello
  int _scanSeq = 0; // 扫码器重挂载序号(errorBuilder 重试用)
  final _ipCtrl = TextEditingController();
  final _tokenCtrl = TextEditingController();
  String? _savedNote;

  @override
  void initState() {
    super.initState();
    // 相机权限交给 mobile_scanner 自己申请(它 start() 内置权限请求);
    // 页面不要再并发申请 —— 两路同时 request 会有一路立即拿到 denied,
    // 插件从此不再恢复,取景器黑屏、扫不出码(真机踩坑)。
    // 配对记忆:打开页面即自动重连上次配对的电脑,免扫码(全部候选 IP 逐试)
    LanReceiver.instance.autoConnect();
    // 连接落回 error/idle 时解除闩锁:失败后二维码可以再扫(重试)
    _rx.state.addListener(_onRxState);
    // 已保存的配对回填手动输入(兜底路径)
    LanReceiver.loadPairing().then((p) {
      final ip = p['ip'];
      final port = p['port'];
      if (!mounted) return;
      if (ip != null && port != null) {
        setState(() {
          _ipCtrl.text = '$ip:$port';
          _tokenCtrl.text = p['token'] ?? '';
          _savedNote = '上次配对:$ip:$port';
        });
      }
    });
  }

  void _onRxState() {
    final p = _rx.state.value.phase;
    if ((p == LanPhase.error || p == LanPhase.idle) && _submitted && mounted) {
      setState(() => _submitted = false);
    }
  }

  @override
  void dispose() {
    _rx.state.removeListener(_onRxState);
    // 接收中退出页面 = 主动断开(传输只在页内进行,v1 不做后台接收)
    _rx.disconnect();
    _ipCtrl.dispose();
    _tokenCtrl.dispose();
    super.dispose();
  }

  void _connectQr(String? raw) {
    if (_submitted || raw == null) return;
    final q = LanQr.parse(raw);
    if (q == null) return; // 非本应用二维码,忽略等下一帧
    setState(() => _submitted = true);
    _rx.connectFromQr(raw);
  }

  void _disconnect() {
    _rx.disconnect();
    setState(() => _submitted = false);
  }

  /// 相机/扫码出错兜底(权限被拒、相机被占用等):可重试、去授权、切手动
  Widget _scanError(MobileScannerException error) {
    return Padding(
      padding: const EdgeInsets.all(24),
      child: Column(
        mainAxisAlignment: MainAxisAlignment.center,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const Icon(Icons.no_photography_outlined, color: kMutedFg, size: 40),
          const SizedBox(height: 12),
          Text(
            '相机不可用:${error.errorCode.message}',
            textAlign: TextAlign.center,
            style: const TextStyle(color: kMutedFg, fontSize: 13),
          ),
          const SizedBox(height: 16),
          FilledButton(
            onPressed: () => setState(() => _scanSeq++),
            child: const Text('重试扫码'),
          ),
          const SizedBox(height: 8),
          OutlinedButton(
            onPressed: () => openAppSettings(),
            child: const Text('去系统设置授权相机'),
          ),
          const SizedBox(height: 8),
          TextButton(
            onPressed: () => setState(() => _manual = true),
            child: const Text('改用手动输入', style: TextStyle(color: kMutedFg)),
          ),
        ],
      ),
    );
  }

  void _connectManual() {
    final t = _ipCtrl.text.trim();
    if (t.isEmpty || _tokenCtrl.text.trim().isEmpty) return;
    final idx = t.lastIndexOf(':');
    if (idx <= 0) {
      _snack('地址格式:IP:端口');
      return;
    }
    final ip = t.substring(0, idx);
    final port = int.tryParse(t.substring(idx + 1));
    if (port == null || port <= 0) {
      _snack('端口不对');
      return;
    }
    setState(() => _submitted = true);
    _rx.connect(ip, port, _tokenCtrl.text.trim()).catchError((Object e) {
      _snack('连不上电脑:$e');
    });
  }

  void _snack(String msg) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg)));
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: const Text('电脑'),
        actions: [
          TextButton(
            onPressed: () => setState(() {
              _manual = !_manual;
              _submitted = false;
            }),
            child: Text(_manual ? '扫码' : '手动输入', style: const TextStyle(color: kFg)),
          ),
        ],
      ),
      body: ListenableBuilder(
        listenable: _rx.state,
        builder: (context, _) {
          final s = _rx.state.value;
          final busy = s.phase == LanPhase.connecting || s.phase == LanPhase.receiving;
          return Column(
            children: [
              Expanded(
                child: s.phase == LanPhase.connected || s.phase == LanPhase.receiving
                    ? _statusCard(s)
                    : _pairArea(s),
              ),
              if (s.phase == LanPhase.receiving) ...[
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      LinearProgressIndicator(
                        value: s.total > 0 ? s.done / s.total : null,
                        minHeight: 6,
                      ),
                      const SizedBox(height: 6),
                      Text(
                        '接收中 ${s.done}/${s.total} · ${s.current}(保持亮屏)',
                        style: const TextStyle(color: kMutedFg, fontSize: 12),
                      ),
                    ],
                  ),
                ),
              ],
              if (busy) const SizedBox.shrink() else const SizedBox(height: 12),
            ],
          );
        },
      ),
    );
  }

  /// 连接后:状态卡(等待/接收/结果)
  Widget _statusCard(LanRxState s) {
    return Padding(
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Card(
            color: kPanel,
            child: Padding(
              padding: const EdgeInsets.all(16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Row(
                    children: [
                      const Icon(Icons.computer, color: kFg, size: 20),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Text(
                          '${s.pcName.isEmpty ? "电脑" : s.pcName} · 已连接',
                          style: const TextStyle(color: kFg, fontSize: 15),
                        ),
                      ),
                      TextButton(
                        onPressed: _disconnect,
                        child: _rxDisconnectLabel(s),
                      ),
                    ],
                  ),
                  const SizedBox(height: 8),
                  Text(
                    s.phase == LanPhase.receiving
                        ? '正在接收成品对,收齐即写进相册(DCIM/ToLive/动图)'
                        : '已就绪。在电脑端「发送手机」页勾选成品点发送,这里会自动接收。',
                    style: const TextStyle(color: kMutedFg, fontSize: 13),
                  ),
                ],
              ),
            ),
          ),
          if (s.lastResult != null)
            Padding(
              padding: const EdgeInsets.only(top: 8),
              child: Text(s.lastResult!, style: const TextStyle(color: kFg, fontSize: 13)),
            ),
          if (s.error != null)
            Padding(
              padding: const EdgeInsets.only(top: 8),
              child: Text(s.error!, style: const TextStyle(color: Colors.redAccent, fontSize: 13)),
            ),
        ],
      ),
    );
  }

  Widget _rxDisconnectLabel(LanRxState s) {
    return Text(
      s.phase == LanPhase.receiving ? '取消' : '断开',
      style: const TextStyle(color: kMutedFg),
    );
  }

  /// 未连接:扫码视图或手动输入
  Widget _pairArea(LanRxState s) {
    if (!_manual) {
      return Stack(
        children: [
          MobileScanner(
            key: ValueKey('scan-$_scanSeq'),
            errorBuilder: (context, error) => _scanError(error),
            onDetect: (cap) => _connectQr(
              cap.barcodes.isEmpty ? null : cap.barcodes.first.rawValue,
            ),
          ),
          Align(
            alignment: Alignment.bottomCenter,
            child: Container(
              margin: const EdgeInsets.all(16),
              padding: const EdgeInsets.all(12),
              decoration: BoxDecoration(
                color: kPanel.withValues(alpha: 0.9),
                borderRadius: BorderRadius.circular(10),
              ),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  const Text(
                    '对准电脑端「发送手机」页的二维码',
                    style: TextStyle(color: kFg, fontSize: 13),
                  ),
                  if (_savedNote != null)
                    Padding(
                      padding: const EdgeInsets.only(top: 4),
                      child: Text(
                        '$_savedNote · 或右上角改手动输入',
                        style: const TextStyle(color: kMutedFg, fontSize: 12),
                      ),
                    ),
                  if (s.error != null)
                    Padding(
                      padding: const EdgeInsets.only(top: 4),
                      child: Text(
                        s.error!,
                        style: const TextStyle(color: Colors.redAccent, fontSize: 12),
                      ),
                    ),
                  if (s.phase == LanPhase.connecting)
                    const Padding(
                      padding: EdgeInsets.only(top: 4),
                      child: Text('连接中…', style: TextStyle(color: kFg, fontSize: 12)),
                    ),
                ],
              ),
            ),
          ),
        ],
      );
    }
    return Padding(
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          const Text('电脑地址(IP:端口)', style: TextStyle(color: kMutedFg, fontSize: 13)),
          TextField(
            controller: _ipCtrl,
            keyboardType: TextInputType.text,
            style: const TextStyle(color: kFg),
            decoration: const InputDecoration(hintText: '192.168.1.5:47123'),
          ),
          const SizedBox(height: 12),
          const Text('配对码', style: TextStyle(color: kMutedFg, fontSize: 13)),
          TextField(
            controller: _tokenCtrl,
            style: const TextStyle(color: kFg, fontFamily: 'monospace'),
            decoration: const InputDecoration(hintText: '电脑端配对码(16 位)'),
          ),
          const SizedBox(height: 16),
          FilledButton(
            onPressed: s.phase == LanPhase.connecting ? null : _connectManual,
            child: Text(s.phase == LanPhase.connecting ? '连接中…' : '连接'),
          ),
          if (_savedNote != null)
            Padding(
              padding: const EdgeInsets.only(top: 8),
              child: Text(_savedNote!, style: const TextStyle(color: kMutedFg, fontSize: 12)),
            ),
          if (s.error != null)
            Padding(
              padding: const EdgeInsets.only(top: 8),
              child: Text(s.error!, style: const TextStyle(color: Colors.redAccent, fontSize: 13)),
            ),
          const Spacer(),
          const Text(
            '手机与电脑需在同一局域网。电脑端第一次监听时会弹防火墙提示,勾选「专用网络」允许;连不上可检查路由器 AP 隔离,或改用手机热点。',
            style: TextStyle(color: kMutedFg, fontSize: 12),
          ),
        ],
      ),
    );
  }
}
