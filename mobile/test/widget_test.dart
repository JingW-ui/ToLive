// 应用冒烟测试:mock 平台通道(媒体/usb/相机/path_provider),验证三页骨架与素材库 v2 分源页签。
// 注意:LibraryPage/CameraPage 有 3s 轮询 Timer,用定步 pump 而非 pumpAndSettle,避免计时器被推进。
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:tolive/main.dart';
import 'package:tolive/services/usb_controller.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  setUp(() {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(const MethodChannel('tolive/media'), (call) async {
      switch (call.method) {
        case 'listVideos':
          return <Map<String, dynamic>>[];
        default:
          return null;
      }
    });
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(const MethodChannel('tolive/usb'), (call) async {
      switch (call.method) {
        case 'detect':
          return <String, dynamic>{'found': false, 'name': '', 'hasPermission': false};
        default:
          return null;
      }
    });
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(const MethodChannel('tolive/camera'), (call) async {
      return <Map<String, dynamic>>[];
    });
    // permission_handler:按 权限码 → granted(1) 的映射返回
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(
            const MethodChannel('flutter.baseflow.com/permissions/methods'), (call) async {
      final args = call.arguments;
      if (args is List) {
        return {for (final p in args) p: 1};
      }
      return <int, int>{};
    });
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(
            const MethodChannel('plugins.flutter.io/path_provider'), (call) async {
      return Directory.systemTemp.path;
    });
  });

  testWidgets('三页骨架 + 素材库 v2 分源页签', (WidgetTester tester) async {
    await tester.pumpWidget(const ToLiveApp());
    await tester.pump(const Duration(milliseconds: 50));
    await tester.pump(const Duration(milliseconds: 50));

    // 素材库:AppBar 与底部导航都有「素材库」;v2 默认停在「相机素材」页签
    expect(find.text('素材库'), findsNWidgets(2));
    expect(find.text('相机素材'), findsOneWidget);
    expect(find.text('内部素材'), findsOneWidget);
    expect(find.text('未连接相机'), findsOneWidget);
    // D36:相机素材页签只显相机内文件,未连接时只有引导文案
    expect(find.text('连接相机后,相机内的素材会显示在这里'), findsOneWidget);

    // 切到相机页(有线直连骨架,usb mock 未发现设备)
    await tester.tap(find.text('相机'));
    await tester.pump(const Duration(milliseconds: 50));
    await tester.pump(const Duration(milliseconds: 50));
    expect(find.text('相机直连'), findsOneWidget);
    expect(find.text('未检测到相机'), findsOneWidget);

    // 切到记录页
    await tester.tap(find.text('记录'));
    await tester.pump(const Duration(milliseconds: 50));
    await tester.pump(const Duration(milliseconds: 50));
    expect(find.text('导出记录'), findsOneWidget);

    // UsbController 单例的轮询计时器须在不变量检查前停掉
    UsbController.instance.stop();
    await tester.pump(const Duration(milliseconds: 1));
  });

  testWidgets('内部素材页签:空态与目录 chips 行', (WidgetTester tester) async {
    await tester.pumpWidget(const ToLiveApp());
    await tester.pump(const Duration(milliseconds: 50));
    await tester.pump(const Duration(milliseconds: 50));

    await tester.tap(find.text('内部素材'));
    await tester.pump(const Duration(milliseconds: 50));
    // 空库时 chips 聚合出「全部 0」
    expect(find.text('全部 0'), findsOneWidget);
    expect(find.text('共 0 个视频'), findsOneWidget);

    UsbController.instance.stop();
    await tester.pump(const Duration(milliseconds: 1));
  });
}
