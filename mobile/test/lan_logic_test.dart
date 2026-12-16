// LAN 接收纯逻辑测试(D39):QR 配对码解析 + 状态机拷贝。
import 'package:flutter_test/flutter_test.dart';

import 'package:tolive/services/lan_receiver.dart';

void main() {
  group('LanQr.parse', () {
    test('标准载荷:token/端口/多 IP 全解析', () {
      final q = LanQr.parse(
          'tolive://lan?token=abc123def4567890&port=47123&ips=192.168.1.5,192.168.56.1');
      expect(q, isNotNull);
      expect(q!.token, 'abc123def4567890');
      expect(q.port, 47123);
      expect(q.ips, ['192.168.1.5', '192.168.56.1']);
    });

    test('非 tolive 协议 / 缺参 → null', () {
      expect(LanQr.parse('https://example.com/?a=1'), isNull);
      expect(
        LanQr.parse('tolive://lan?port=47123&ips=192.168.1.5'),
        isNull, // 缺 token
      );
      expect(
        LanQr.parse('tolive://lan?token=t&port=abc&ips=192.168.1.5'),
        isNull, // 端口非法
      );
      expect(
        LanQr.parse('tolive://lan?token=t&port=47123'),
        isNull, // 缺 ips
      );
    });

    test('含空白与多余文本的原始扫码串 → 仍可解析(trim 容错)', () {
      final q = LanQr.parse('  tolive://lan?token=tok&port=47123&ips=10.0.2.2  ');
      expect(q, isNotNull);
      expect(q!.ips, ['10.0.2.2']);
    });
  });

  group('LanRxState.copyWith', () {
    test('部分字段拷贝,未给字段保持', () {
      const s = LanRxState(
        phase: LanPhase.receiving,
        pcName: 'JING-PC',
        done: 2,
        total: 12,
        current: 'a.jpg',
      );
      final s2 = s.copyWith(done: 3, current: 'b.mp4');
      expect(s2.phase, LanPhase.receiving);
      expect(s2.pcName, 'JING-PC');
      expect(s2.total, 12);
      expect(s2.done, 3);
      expect(s2.current, 'b.mp4');
    });

    test('clearError / clearResult 置空语义', () {
      const s = LanRxState(error: 'x', lastResult: 'y');
      expect(s.copyWith(error: 'z').error, 'z'); // 给新值覆盖
      expect(s.copyWith(clearError: true).error, isNull);
      expect(s.copyWith(clearError: true).lastResult, 'y'); // 不串位
      expect(s.copyWith(clearResult: true).lastResult, isNull);
    });
  });

  group('LanQr.parse —— PC 端真实载荷格式(扫码链路锁定)', () {
    // 生成器:settings.lanToken = 16 位 hex;ips = 默认路由 IP + 私网候选,逗号连接
    const real = 'tolive://lan?token=88b59f425df0d61e9ca5178b6a10432d'
        '&port=47123'
        '&ips=192.168.5.23,192.168.137.1,172.20.10.1';
    test('逐字段解析', () {
      final q = LanQr.parse(real);
      expect(q, isNotNull);
      expect(q!.token, '88b59f425df0d61e9ca5178b6a10432d');
      expect(q.port, 47123);
      expect(q.ips.length, 3);
      expect(q.ips.first, '192.168.5.23'); // 默认路由出口排最前,先试
    });
    test('scheme/host 大小写与尾随逗号容错', () {
      final q = LanQr.parse('TOlive://LAN?token=t&port=47123&ips=10.0.0.2,');
      expect(q, isNotNull);
      expect(q!.ips, ['10.0.0.2']); // 尾逗号不产生空项
    });
  });
}
