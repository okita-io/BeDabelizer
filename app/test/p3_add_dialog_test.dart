import 'package:flutter/services.dart' show LogicalKeyboardKey;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'p2_helpers.dart';

void main() {
  testWidgets('Add operation has a close button, a count and a Recent list', (
    tester,
  ) async {
    await startApp(tester);
    await tester.tap(find.byKey(const Key('add-operation')));
    await until(tester, find.byKey(const Key('catalog-search')));

    // The count follows the filter.
    final all = tester
        .widget<Text>(find.byKey(const Key('catalog-count')))
        .data!;
    expect(all, matches(RegExp(r'^\d+ operations$')));
    expect(find.byKey(const Key('catalog-recent')), findsNothing);
    await tester.enterText(find.byKey(const Key('catalog-search')), 'flip');
    await tester.pump();
    expect(
      tester.widget<Text>(find.byKey(const Key('catalog-count'))).data,
      matches(RegExp(r'^\d+ of \d+ operations$')),
    );

    // The close button leaves without adding anything.
    await tester.tap(find.byKey(const Key('catalog-close')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('catalog-search')), findsNothing);
    expect(find.byTooltip('Move up'), findsNothing);

    // Escape closes it too.
    await tester.tap(find.byKey(const Key('add-operation')));
    await until(tester, find.byKey(const Key('catalog-search')));
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('catalog-search')), findsNothing);

    // An added operation is listed under Recent the next time.
    await addOperation(tester, 'flip', 'Flip horizontal');
    await tester.tap(find.byKey(const Key('add-operation')));
    await until(tester, find.byKey(const Key('catalog-recent')));
    expect(find.text('Flip horizontal'), findsWidgets);
  });
}
