import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'p2_helpers.dart';

void main() {
  testWidgets('the preview title names the picture it shows', (tester) async {
    final root = await startApp(tester);
    await openImage(tester, root);
    expect(find.textContaining('original image'), findsOneWidget);
    await addOperation(tester, 'flip', 'Flip horizontal');
    await until(tester, find.textContaining('output of line 1 (Flip'));
  });

  testWidgets('Compare pickers line up and say which output is after', (
    tester,
  ) async {
    final root = await startApp(tester);
    await openImage(tester, root);
    await addOperation(tester, 'flip', 'Flip horizontal');
    await addOperation(tester, 'flip', 'Flip vertical');
    await until(tester, find.byKey(const Key('compare')));
    await tester.tap(find.byKey(const Key('compare')));
    await until(tester, find.byKey(const Key('compare-after-line')));

    final before = tester.getRect(find.byKey(const Key('compare-before-line')));
    final after = tester.getRect(find.byKey(const Key('compare-after-line')));
    expect(after.width, before.width);
    expect(
      find.textContaining('Output of line 2 (Flip vertical)'),
      findsWidgets,
    );
  });
}
