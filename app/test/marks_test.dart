import 'package:bedabelizer/marks.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  test(
    'marks are read from the preview reply and bad entries are left out',
    () {
      final marks = PreviewMarks.fromJson({
        'points': [
          [1, 2],
          [3],
          'x',
        ],
        'lines': [
          [0, 0, 10, 5.5],
        ],
        'boxes': [
          [2, 3, 4, 5],
          [1, 2, 'w', 4],
        ],
      });
      expect(marks.points, [const Offset(1, 2)]);
      expect(marks.lines, [(Offset.zero, const Offset(10, 5.5))]);
      expect(marks.boxes, [const Rect.fromLTWH(2, 3, 4, 5)]);
      expect(marks.count, 3);
      expect(PreviewMarks.fromJson(null).isEmpty, isTrue);
      expect(PreviewMarks.fromJson({'points': 'none'}).isEmpty, isTrue);
    },
  );
}
