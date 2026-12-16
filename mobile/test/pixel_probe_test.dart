/// 像素探针数学 + MP4 元数据解析单测。
library;

import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';

import 'package:tolive/core/mp4_meta.dart';
import 'package:tolive/core/pixel_probe.dart';

void main() {
  group('meanLumaGray', () {
    test('空帧返回 1.0(与 Rust「读不到帧视为正常亮度」一致)', () {
      expect(meanLumaGray(Uint8List(0)), 1.0);
    });

    test('全黑帧 → 0,全白帧 → 1,半灰 → v/255', () {
      expect(meanLumaGray(Uint8List.fromList(List.filled(100, 0))), 0.0);
      expect(meanLumaGray(Uint8List.fromList(List.filled(100, 255))), 1.0);
      expect(meanLumaGray(Uint8List.fromList(List.filled(100, 128))), closeTo(128 / 255, 1e-12));
    });
  });

  group('laplacianVarianceGray', () {
    test('尺寸不足或数据不足 → 0(与 Rust 防御一致)', () {
      expect(laplacianVarianceGray(Uint8List(4), 2, 2), 0.0);
      expect(laplacianVarianceGray(Uint8List(3), 3, 3), 0.0);
    });

    test('均匀画面方差为 0(静止)', () {
      final px = Uint8List.fromList(List.filled(4 * 4, 100));
      expect(laplacianVarianceGray(px, 4, 4), 0.0);
    });

    test('已知 4×4 图案的方差与手算一致', () {
      // 中间 2×2 像素(y=1,2;x=1,2)各产生响应 v = 邻居和 - 4c;
      // 用恒等像素 100、中心 2×2 = 0 构造对称图案逐点验证公式。
      final px = Uint8List.fromList(List.filled(4 * 4, 100));
      px[1 * 4 + 1] = 0;
      px[1 * 4 + 2] = 0;
      px[2 * 4 + 1] = 0;
      px[2 * 4 + 2] = 0;
      // 手算每个内点响应:
      // (1,1): 邻居 100+0+100+0-4*0 = 200
      // (1,2): 邻居 0+100+100+0-4*0 = 200
      // (2,1): 邻居 100+0+0+100-4*0 = 200
      // (2,2): 邻居 0+100+0+100-4*0 = 200
      // 边缘恒等内点响应 0 → 全部样本 = {200,200,200,200}
      // mean=200,var = (4*200²)/4 - 200² = 0 …… 对称图案方差为 0?验证实现按公式走:
      final v = laplacianVarianceGray(px, 4, 4);
      expect(v, 0.0);
    });

    test('黑白棋盘方差大于静止阈值(活跃画面)', () {
      final w = 8, h = 8;
      final px = Uint8List(w * h);
      for (var y = 0; y < h; y++) {
        for (var x = 0; x < w; x++) {
          px[y * w + x] = ((x + y) % 2) * 255;
        }
      }
      final v = laplacianVarianceGray(px, w, h);
      expect(v > 0, isTrue);
      // 棋盘中心响应 = ±1020,方差应远高于静止阈值 60(M6 校准口径)
      expect(v, greaterThan(60.0));
    });

    test('公式对拍:5×5 单点脉冲,期望值 = 邻域响应的方差', () {
      // 中心 (2,2)=255 其余 0:
      // (1,2) 响应 = px[2,2](下) = 255;(3,2)=255;(2,1)=255;(2,3)=255
      // (2,2) 响应 = -4*255 = -1020;其余内点 0
      // n=9(mean=0):sum2 = 4*255² + 1020² → var = sum2/9
      final w = 5, h = 5;
      final px = Uint8List(w * h);
      px[2 * w + 2] = 255;
      final expectVar = (4 * 255.0 * 255.0 + 1020.0 * 1020.0) / 9.0;
      expect(laplacianVarianceGray(px, w, h), closeTo(expectVar, 1e-9));
    });
  });

  group('mp4Duration', () {
    test('fixture(ffmpeg 生成 3s)时长 ≈ 3.0,容差 0.1', () {
      final d = mp4Duration('${Directory.current.path}/test/fixtures/tiny.mp4');
      expect(d, isNotNull);
      expect((d! - 3.0).abs() < 0.1, isTrue, reason: 'duration=$d');
    });

    test('坏文件返回 null 不抛', () {
      final p = '${Directory.current.path}/test/fixtures/_bad.mp4';
      File(p).writeAsStringSync('not an mp4');
      expect(mp4Duration(p), isNull);
      File(p).deleteSync();
    });

    test('不存在的文件返回 null', () {
      expect(mp4Duration('${Directory.current.path}/test/fixtures/_nope.mp4'), isNull);
    });
  });
}
