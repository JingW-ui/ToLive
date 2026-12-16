// 素材库 v2 纯逻辑:分源 / 目录标签聚合 / 排序 / 展示格式化。
import 'package:flutter_test/flutter_test.dart';

import 'package:tolive/models.dart';
import 'package:tolive/services/library_service.dart';

MediaCard card(
  String filename, {
  String bucket = '',
  int mtime = 0,
  int size = 0,
  double dur = 0,
}) =>
    MediaCard(
      path: '/x/$filename',
      filename: filename,
      duration: dur,
      size: size,
      mtime: mtime,
      bucket: bucket,
    );

void main() {
  group('folderLabel', () {
    test('剥掉 DCIM 前缀后拼接', () {
      expect(folderLabel('DCIM/Camera/'), 'Camera');
      expect(folderLabel('DCIM/ToLive/原片/'), 'ToLive/原片');
      expect(folderLabel('Movies/'), 'Movies');
      expect(folderLabel(''), '其他');
    });
  });

  group('folderChips(全部优先 + 数量降序)', () {
    test('聚合各目录计数', () {
      final cards = [
        card('a', bucket: 'DCIM/Camera/'),
        card('b', bucket: 'DCIM/Camera/'),
        card('c', bucket: 'DCIM/Camera/'),
        card('d', bucket: 'Movies/'),
        card('e', bucket: 'Movies/'),
      ];
      expect(folderChips(cards), [
        ('全部', 5),
        ('Camera', 3),
        ('Movies', 2),
      ]);
    });
  });

  group('内部素材 chips(全量手机视频,含 DJI/ToLive 目录)', () {
    test('聚合各目录计数,相机导出的成品目录也是普通目录', () {
      final cards = [
        card('DJI_a.MP4', bucket: 'DCIM/DJI/'),
        card('v1', bucket: 'DCIM/Camera/'),
        card('v2', bucket: 'Movies/'),
        card('pair', bucket: 'DCIM/ToLive/动图/'),
        card('pair2', bucket: 'DCIM/ToLive/动图/'),
      ];
      final chips = folderChips(cards);
      // 首项「全部」;其余按数量降序(同数量次序不保证 —— Dart sort 非稳定)
      expect(chips.first, ('全部', 5));
      expect(chips[1], ('ToLive/动图', 2));
      final rest = {
        for (final (label, n) in chips.skip(2)) label: n,
      };
      expect(rest, {'Camera': 1, 'DJI': 1, 'Movies': 1});
    });
  });

  group('sortCards', () {
    test('最近优先 = mtime 降序(默认口径:优先显示最近的视频)', () {
      final cards = [card('a', mtime: 100), card('b', mtime: 300), card('c', mtime: 200)];
      sortCards(cards, SortMode.recent);
      expect(cards.map((m) => m.filename).toList(), ['b', 'c', 'a']);
    });
    test('最早优先 / 最大在前 / 最长在前', () {
      final cards = [
        card('a', mtime: 100, size: 10, dur: 30),
        card('b', mtime: 300, size: 30, dur: 10),
        card('c', mtime: 200, size: 20, dur: 20),
      ];
      sortCards(cards, SortMode.oldest);
      expect(cards.map((m) => m.filename).toList(), ['a', 'c', 'b']);
      sortCards(cards, SortMode.largest);
      expect(cards.map((m) => m.filename).toList(), ['b', 'c', 'a']);
      sortCards(cards, SortMode.longest);
      expect(cards.map((m) => m.filename).toList(), ['a', 'c', 'b']);
    });
  });

  group('展示格式化', () {
    test('sizeLabel/dateLabel/durLabel', () {
      expect(fmtSize(500), '0K');
      expect(fmtSize(1 << 20), '1M');
      expect(fmtSize(1536 << 20), '1.5G');
      expect(fmtDuration(65), '1:05');
      expect(fmtDuration(3661), '1:01:01');
    });
  });
}
