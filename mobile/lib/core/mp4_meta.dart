/// MP4 盒子扫描:仅元数据、不解码 —— 时长来自 moov/mvhd,口径与 ffprobe 一致。
/// 移动端没有 ffprobe;moov 在文件尾(边录边写)时按盒大小顺序跳过,不整读文件。
library;

import 'dart:io';
import 'dart:typed_data';

/// 读 MP4 时长(秒);解析失败/损坏返回 null(调用方决定跳过)。
double? mp4Duration(String path) {
  RandomAccessFile? f;
  try {
    f = File(path).openSync();
    return _durationFrom(f);
  } catch (_) {
    return null;
  } finally {
    f?.closeSync();
  }
}

const int _maxSkip = 1 << 30; // 单盒上限 1GiB:损坏文件防失控

double? _durationFrom(RandomAccessFile f) {
  final size = f.lengthSync();
  var pos = 0;
  while (pos + 8 <= size) {
    f.setPositionSync(pos);
    final head = _readExact(f, 8);
    if (head == null) {
      return null;
    }
    final b = ByteData.sublistView(head);
    var boxSize = b.getUint32(0);
    final type = String.fromCharCodes(head.sublist(4, 8));
    var headerLen = 8;
    if (boxSize == 1) {
      // 64 位 largesize
      final big = _readExact(f, 8);
      if (big == null) {
        return null;
      }
      boxSize = ByteData.sublistView(big).getUint64(0);
      headerLen = 16;
    } else if (boxSize == 0) {
      boxSize = size - pos; // 到文件尾
    }
    if (boxSize < headerLen || pos + boxSize > size) {
      return null;
    }
    if (type == 'moov') {
      final d = _moovDuration(f, pos + headerLen, pos + boxSize);
      if (d != null) {
        return d;
      }
    }
    if (boxSize > _maxSkip) {
      return null;
    }
    pos += boxSize;
  }
  return null;
}

/// 在 moov 内找 mvhd:timescale/duration → 秒
double? _moovDuration(RandomAccessFile f, int start, int end) {
  var pos = start;
  while (pos + 8 <= end) {
    f.setPositionSync(pos);
    final head = _readExact(f, 8);
    if (head == null) {
      return null;
    }
    final b = ByteData.sublistView(head);
    final boxSize = b.getUint32(0);
    final type = String.fromCharCodes(head.sublist(4, 8));
    if (boxSize < 8 || pos + boxSize > end) {
      return null;
    }
    if (type == 'mvhd') {
      final body = _readExact(f, boxSize - 8);
      if (body == null || body.length < 20) {
        return null;
      }
      final bd = ByteData.sublistView(body);
      final version = body[0];
      if (version == 1) {
        // v1: ver+flags(4) ctime(8) mtime(8) timescale(4) duration(8)
        if (body.length < 28) {
          return null;
        }
        final timescale = bd.getUint32(20);
        final duration = bd.getUint64(24);
        if (timescale <= 0) {
          return null;
        }
        return duration / timescale;
      }
      // v0: ver+flags(4) ctime(4) mtime(4) timescale(4) duration(4)
      final timescale = bd.getUint32(12);
      final duration = bd.getUint32(16);
      if (timescale <= 0) {
        return null;
      }
      return duration / timescale;
    }
    pos += boxSize;
  }
  return null;
}

Uint8List? _readExact(RandomAccessFile f, int n) {
  try {
    final out = f.readSync(n);
    return out.length == n ? out : null;
  } catch (_) {
    return null;
  }
}
