/// 导出记录:JSONL 追加存储(应用支持目录 records.jsonl),重启后可复查。
library;

import 'dart:convert';
import 'dart:io';

import '../models.dart';

class RecordsStore {
  final File file;
  RecordsStore(this.file);

  Future<List<ExportRow>> loadAll() async {
    if (!file.existsSync()) {
      return [];
    }
    final rows = <ExportRow>[];
    for (final line in file.readAsLinesSync()) {
      if (line.trim().isEmpty) continue;
      try {
        rows.add(ExportRow.fromJson(jsonDecode(line) as Map<String, dynamic>));
      } catch (_) {}
    }
    return rows.reversed.toList();
  }

  /// 追加链尾:并发导出时串行化写盘,防止交叉写坏 JSONL(D38)
  Future<void> _tail = Future.value();

  Future<void> append(ExportRow row) {
    final result = _tail.then((_) async {
      file.parent.createSync(recursive: true);
      final sink = file.openWrite(mode: FileMode.append);
      sink.writeln(jsonEncode(row.toJson()));
      await sink.flush();
      await sink.close();
    });
    _tail = result.catchError((Object _) {});
    return result;
  }
}
