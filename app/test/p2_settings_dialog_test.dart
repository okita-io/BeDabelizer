import 'package:flutter/services.dart' show LogicalKeyboardKey;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'p2_helpers.dart';

void main() {
  testWidgets('Settings closes on Escape and on its close button', (
    tester,
  ) async {
    await startApp(tester);
    await tester.tap(find.byKey(const Key('settings')));
    await until(tester, find.byKey(const Key('settings-done')));
    // A click inside the dialog first, as a user would, then Escape.
    await tester.tap(find.text('Settings'));
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    for (var i = 0; i < 10; i++) {
      await tester.pump(const Duration(milliseconds: 50));
    }
    expect(find.byKey(const Key('settings-done')), findsNothing);

    await tester.tap(find.byKey(const Key('settings')));
    await until(tester, find.byKey(const Key('settings-done')));
    await tester.tap(find.byKey(const Key('settings-close')));
    for (var i = 0; i < 10; i++) {
      await tester.pump(const Duration(milliseconds: 50));
    }
    expect(find.byKey(const Key('settings-done')), findsNothing);
  });

  testWidgets('a tall Settings shows its scrollbar', (tester) async {
    await startApp(tester);
    tester.view.physicalSize = const Size(1100, 500);
    await tester.pump();
    await tester.tap(find.byKey(const Key('settings')));
    await until(tester, find.byKey(const Key('settings-done')));
    await until(tester, find.byKey(const Key('settings-scrollbar')));
    final bar = tester.widget<Scrollbar>(
      find.byKey(const Key('settings-scrollbar')),
    );
    expect(bar.thumbVisibility, isTrue);
  });
}
