import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'p2_helpers.dart';

void main() {
  testWidgets(
    'selecting lines with and without markers keeps the zoom and the header',
    (tester) async {
      final root = await startApp(tester);
      await openImage(tester, root, width: 1600, height: 800);
      await addOperation(tester, 'flip', 'Flip horizontal');
      await addOperation(tester, 'point', 'Point');
      await until(tester, find.byKey(const Key('point-marker-Point')));
      await tester.pump(const Duration(milliseconds: 400));

      String zoom() => tester
          .widget<Text>(
            find.descendant(
              of: find.byKey(const Key('zoom-percent')),
              matching: find.byType(Text),
            ),
          )
          .data!;
      Rect title() => tester.getRect(find.byKey(const Key('preview-title')));

      final withMarker = (zoom(), title());
      await tester.tap(find.text('Flip horizontal').first);
      for (var i = 0; i < 10; i++) {
        await tester.pump(const Duration(milliseconds: 50));
      }
      expect(find.byKey(const Key('point-marker-Point')), findsNothing);
      expect(zoom(), withMarker.$1, reason: 'the zoom did not jump');
      expect(title(), withMarker.$2, reason: 'the header did not move');
    },
  );
}
