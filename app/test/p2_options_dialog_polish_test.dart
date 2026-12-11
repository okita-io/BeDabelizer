import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'p2_helpers.dart';

void main() {
  testWidgets(
    'Extend canvas lists top, right, bottom, left in px and resets to defaults',
    (tester) async {
      await startApp(tester);
      await addOperation(tester, 'extend', 'Extend canvas (pixels)');
      await tester.tap(find.byTooltip('Options').last);
      await until(tester, find.text('Apply'));

      double topOf(String label) =>
          tester.getTopLeft(find.widgetWithText(TextFormField, label)).dy;
      expect(topOf('Top'), lessThan(topOf('Right')));
      expect(topOf('Right'), lessThan(topOf('Bottom')));
      expect(topOf('Bottom'), lessThan(topOf('Left')));
      expect(find.text('px'), findsNWidgets(4));

      await tester.enterText(find.widgetWithText(TextFormField, 'Top'), '25');
      await tester.pump();
      expect(find.widgetWithText(TextFormField, '25'), findsOneWidget);
      await tester.tap(find.byKey(const Key('options-reset')));
      await tester.pump();
      expect(find.widgetWithText(TextFormField, '25'), findsNothing);
      expect(find.widgetWithText(TextFormField, '0'), findsNWidgets(4));
    },
  );
}
