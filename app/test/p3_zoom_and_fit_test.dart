import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'p2_helpers.dart';

void main() {
  testWidgets(
    'Fit is always there, 100% is one tap, and zoomed views show where they are',
    (tester) async {
      final root = await startApp(tester);
      await openImage(tester, root, name: 'big.png', width: 1600, height: 800);
      final viewer = find.byKey(const Key('preview-viewer'));
      final fit = find.byKey(const Key('reset-view'));

      // At fit: Fit is shown but idle, and there are no scroll bars.
      expect(fit, findsOneWidget);
      expect(tester.widget<ActionChip>(fit).onPressed, isNull);
      expect(find.byKey(const Key('scroll-indicators')), findsNothing);

      // The controls sit below the picture area, never over it.
      final controls = tester.getRect(find.byKey(const Key('zoom-control')));
      expect(controls.top, greaterThanOrEqualTo(tester.getRect(viewer).bottom));

      // 100% on a 1600 px picture is zoomed in, so the bars appear.
      await tester.tap(find.byKey(const Key('actual-size')));
      await tester.pump();
      expect(find.text('100%'), findsWidgets);
      expect(find.byKey(const Key('scroll-indicator-x')), findsOneWidget);
      expect(find.byKey(const Key('scroll-indicator-y')), findsOneWidget);
      expect(tester.widget<ActionChip>(fit).onPressed, isNotNull);

      await tester.tap(fit);
      await tester.pump();
      expect(find.byKey(const Key('scroll-indicators')), findsNothing);
      expect(tester.widget<ActionChip>(fit).onPressed, isNull);
    },
  );
}
