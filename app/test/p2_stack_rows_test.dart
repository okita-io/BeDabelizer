import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'p2_helpers.dart';

void main() {
  testWidgets('row summaries use labels, not ids, and show whole on hover', (
    tester,
  ) async {
    await startApp(tester);
    await addOperation(tester, 'save', 'Save');
    final tips = tester
        .widgetList<Tooltip>(
          find.byWidgetPredicate(
            (widget) =>
                widget is Tooltip &&
                widget.key is ValueKey<String> &&
                (widget.key! as ValueKey<String>).value.startsWith(
                  'summary-tip-',
                ),
          ),
        )
        .toList();
    expect(tips, hasLength(1));
    final summary = tips.single.message!;
    expect(summary, isNot(contains('_')), reason: summary);
    expect(find.text(summary), findsOneWidget, reason: 'the row shows it');
  });

  testWidgets('row buttons are at least 30 points and double-click edits', (
    tester,
  ) async {
    await startApp(tester);
    await addOperation(tester, 'flip', 'Flip horizontal');
    for (final tip in ['Move up', 'Move down', 'Options']) {
      final size = tester.getSize(find.byTooltip(tip).first);
      expect(size.width, greaterThanOrEqualTo(30), reason: tip);
    }
    final name = find.descendant(
      of: find.byKey(const Key('stack-pane')),
      matching: find.text('Flip horizontal'),
    );
    await tester.tap(name);
    await tester.pump(const Duration(milliseconds: 80));
    await tester.tap(name);
    await until(tester, find.text('Apply'));
  });

  testWidgets('the Add dialog names its groups and hides operation ids', (
    tester,
  ) async {
    await startApp(tester);
    await tester.tap(find.byKey(const Key('add-operation')));
    await until(tester, find.byKey(const Key('catalog-search')));
    expect(
      find.descendant(
        of: find.byKey(const Key('group-Geometry')),
        matching: find.text('Geometry'),
      ),
      findsOneWidget,
    );
    await tester.enterText(find.byKey(const Key('catalog-search')), 'flip');
    await tester.pump();
    expect(find.textContaining('flip_'), findsNothing);
    expect(find.textContaining(' · '), findsNothing);
  });
}
