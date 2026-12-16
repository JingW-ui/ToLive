/// 像素探针数学 —— 与 crates/tolive-mp/src/ffmpeg.rs 的灰度口径逐位对齐:
/// 亮度 = 64×36 灰度均值;清晰度 = 160×90 灰度上 4 邻域拉普拉斯的总体方差。
/// 灰度字节由 Kotlin 插件(MediaCodec/MediaMetadataRetriever + 缩放)供给。
library;

import 'dart:typed_data';

/// 灰度帧平均亮度(8bit 归一)。空帧返回 1.0 —— 与 Rust「读不到帧视为正常亮度,
/// 不触发跳黑」一致。
double meanLumaGray(Uint8List px) {
  if (px.isEmpty) {
    return 1.0;
  }
  var sum = 0;
  for (final b in px) {
    sum += b;
  }
  return sum / px.length / 255.0;
}

/// 4 邻域拉普拉斯响应的总体方差(sum2/n - mean²),0-255 像素尺度。
double laplacianVarianceGray(Uint8List px, int w, int h) {
  if (w < 3 || h < 3 || px.length < w * h) {
    return 0.0;
  }
  var sum = 0.0, sum2 = 0.0;
  var n = 0;
  for (var y = 1; y < h - 1; y++) {
    for (var x = 1; x < w - 1; x++) {
      final i = y * w + x;
      final v = (px[i - 1] + px[i + 1] + px[i - w] + px[i + w]) - 4.0 * px[i];
      sum += v;
      sum2 += v * v;
      n++;
    }
  }
  if (n == 0) {
    return 0.0;
  }
  final mean = sum / n;
  return sum2 / n - mean * mean;
}
