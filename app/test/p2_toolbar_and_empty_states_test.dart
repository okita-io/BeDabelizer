import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'p2_helpers.dart';

void main() {
  testWidgets('empty stack and empty preview offer a button', (tester) async {
    await startApp(tester);
    expect(find.byKey(const Key('empty-add-operation')), findsOneWidget);
    expect(find.byKey(const Key('empty-open-image')), findsOneWidget);
    await tester.tap(find.byKey(const Key('empty-add-operation')));
    await until(tester, find.byKey(const Key('catalog-search')));
  });

  testWidgets('toolbar buttons carry an icon and a tooltip', (tester) async {
    await startApp(tester);
    for (final tip in [
      'Open an image to preview the stack on',
      'Open a saved stack file',
      'Save the stack to a file',
      'Start a new, empty stack',
    ]) {
      expect(find.byTooltip(tip), findsOneWidget, reason: tip);
    }
    expect(
      find.descendant(
        of: find.byTooltip('Open a saved stack file'),
        matching: find.byType(Icon),
      ),
      findsOneWidget,
    );
  });

  testWidgets('Run says why it is off, and the folder buttons stay one line', (
    tester,
  ) async {
    await startApp(tester);
    final tip = tester.widget<Tooltip>(
      find.ancestor(
        of: find.byKey(const Key('run-batch')),
        matching: find.byType(Tooltip),
      ),
    );
    expect(tip.message, 'Choose an input folder.');
    for (final label in ['Input folder', 'Output folder']) {
      expect(tester.getSize(find.text(label)).height, lessThan(24));
    }
  });
}
