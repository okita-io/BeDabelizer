import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'p2_helpers.dart';

void main() {
  testWidgets('Fill alpha labels its swatch and shows a clear on state', (
    tester,
  ) async {
    final root = await startApp(tester);
    await openImage(tester, root);
    final chip = find.byKey(const Key('alpha-backdrop'));
    expect(find.byKey(const Key('alpha-backdrop-label')), findsNothing);
    expect(tester.widget<FilterChip>(chip).selected, isFalse);

    await tester.tap(chip);
    await until(tester, find.byKey(const Key('alpha-backdrop-color')));
    expect(find.text('Backdrop'), findsOneWidget);
    final on = tester.widget<FilterChip>(chip);
    expect(on.selected, isTrue);
    expect(on.side, isNotNull);
    expect((on.avatar! as Icon).icon, Icons.check);
  });
}
