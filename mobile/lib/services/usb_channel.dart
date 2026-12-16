/// tolive/usb 平台通道封装(UsbBridge.kt 的 Dart 面)—— 有线(MTP)直连。
/// 检测 DJI USB 设备 → USB 权限 → MTP 会话 → 枚举 DCIM 视频 → importFile 流式导入。
/// 事件由 Kotlin 侧 invokeMethod("event") 推送,经 [onEvent] 分发(导入进度/拔线)。
library;

import 'package:flutter/services.dart';

/// USB 设备检测结果
class UsbInfo {
  final bool found;
  final String name;
  final bool hasPermission;
  /// 接口描述符摘要(排障用)
  final String desc;
  /// 已挂载且含 DCIM 的相机存储根目录(MSC 模式下系统自动挂载);null = 未挂载
  final String? mountedDir;
  const UsbInfo({
    required this.found,
    required this.name,
    required this.hasPermission,
    this.desc = '',
    this.mountedDir,
  });

  factory UsbInfo.fromMap(Map<Object?, Object?> m) => UsbInfo(
        found: m['found'] == true,
        name: m['name'] as String? ?? '',
        hasPermission: m['hasPermission'] == true,
        desc: m['desc'] as String? ?? '',
        mountedDir: m['mountedDir'] as String?,
      );
}

/// 相机存储(内置存储 / SD 卡)
class UsbStorage {
  final int id;
  final String description;
  final int maxCapacity;
  final int freeSpace;
  const UsbStorage({
    required this.id,
    required this.description,
    required this.maxCapacity,
    required this.freeSpace,
  });

  factory UsbStorage.fromMap(Map<Object?, Object?> m) => UsbStorage(
        id: (m['id'] as num?)?.toInt() ?? 0,
        description: m['description'] as String? ?? '',
        maxCapacity: (m['maxCapacity'] as num?)?.toInt() ?? 0,
        freeSpace: (m['freeSpace'] as num?)?.toInt() ?? 0,
      );
}

/// 相机内视频文件(MTP 对象)
class UsbFile {
  final int handle;
  final int storageId;
  final String name;
  /// 相机内路径(如 DCIM/DJI_MEDIA/DJI_xxx.MP4)
  final String path;
  final int size;
  /// 秒(与 MediaStore DATE_MODIFIED 同口径)
  final int mtime;
  const UsbFile({
    required this.handle,
    required this.storageId,
    required this.name,
    required this.path,
    required this.size,
    required this.mtime,
  });

  factory UsbFile.fromMap(Map<Object?, Object?> m) => UsbFile(
        handle: (m['handle'] as num?)?.toInt() ?? 0,
        storageId: (m['storageId'] as num?)?.toInt() ?? 0,
        name: m['name'] as String? ?? '',
        path: m['path'] as String? ?? '',
        size: (m['size'] as num?)?.toInt() ?? 0,
        mtime: (m['mtime'] as num?)?.toInt() ?? 0,
      );

  String get sizeLabel {
    if (size >= 1 << 30) return '${(size / (1 << 30)).toStringAsFixed(1)}G';
    if (size >= 1 << 20) return '${(size / (1 << 20)).toStringAsFixed(0)}M';
    return '${(size / (1 << 10)).toStringAsFixed(0)}K';
  }
}

class UsbChannel {
  static const MethodChannel _ch = MethodChannel('tolive/usb');
  static void Function(Map<String, dynamic>)? _onEvent;

  /// 注册事件回调(导入进度 / 拔线),重复调用覆盖
  static void onEvent(void Function(Map<String, dynamic>)? cb) {
    _onEvent = cb;
    _ch.setMethodCallHandler((call) async {
      if (call.method == 'event' && call.arguments is Map) {
        final cb = _onEvent;
        if (cb != null) cb(Map<String, dynamic>.from(call.arguments as Map));
      }
      return null;
    });
  }

  /// 检测 DJI USB 设备(廉价轮询用);无 USB 服务返回 null
  static Future<UsbInfo?> detect() async {
    final m = await _ch.invokeMethod<Map>('detect');
    return m == null ? null : UsbInfo.fromMap(m);
  }

  /// 弹系统 USB 权限窗并等待授权结果
  static Future<bool> requestPermission({int timeoutMs = 25000}) async {
    final ok = await _ch.invokeMethod<bool>('requestPermission', {
      'timeoutMs': timeoutMs,
    });
    return ok == true;
  }

  /// 建立 MTP 会话,返回设备名 + 存储列表
  static Future<({String name, List<UsbStorage> storages})> open() async {
    final m = (await _ch.invokeMethod<Map>('open'))!;
    final storages = ((m['storages'] as List?) ?? const [])
        .whereType<Map>()
        .map(UsbStorage.fromMap)
        .toList();
    return (name: m['name'] as String? ?? '', storages: storages);
  }

  /// 枚举全部存储 DCIM 树下的 MP4(新的在前)
  static Future<List<UsbFile>> listFiles() async {
    final list = (await _ch.invokeListMethod<Object?>('listFiles')) ?? const [];
    return list.whereType<Map>().map(UsbFile.fromMap).toList();
  }

  /// 导入单个文件到手机相册,返回落库后的本地路径
  static Future<({String path, String name})> import(UsbFile f) async {
    final m = (await _ch.invokeMethod<Map>('import', {
      'handle': f.handle,
      'size': f.size,
      'name': f.name,
    }))!;
    return (path: m['path'] as String? ?? '', name: m['name'] as String? ?? f.name);
  }

  /// 批量导入(逐个推送 importProgress 事件),返回成功个数
  static Future<int> importAll(List<UsbFile> files) async {
    final n = await _ch.invokeMethod<int>('importAll', {
      'files': [
        for (final f in files) {'handle': f.handle, 'size': f.size, 'name': f.name},
      ],
    });
    return n ?? 0;
  }

  static Future<void> close() => _ch.invokeMethod('close');

  /// USB 直连探测(存储卷挂载 / 网络接口 / DJI 私有接口 DUML 应答),排障用
  static Future<List<String>> probe() async {
    final list = (await _ch.invokeListMethod<String>('probe')) ?? const [];
    return list;
  }
}
