import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'p2_helpers.dart';

void main() {
  testWidgets('the two panes share one surface ramp', (tester) async {
    tester.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
    addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
    await startApp(tester);
    final scheme = Theme.of(
      tester.element(find.byKey(const Key('preview-pane'))),
    ).colorScheme;
    final preview = tester.widget<ColoredBox>(
      find
          .descendant(
            of: find.byKey(const Key('preview-pane')),
            matching: find.byType(ColoredBox),
          )
          .first,
    );
    // The stack pane is painted by the scaffold. The preview pane sits one step up
    // the same ramp, not at the far end of it.
    expect(preview.color, scheme.surfaceContainerLow);
  });
}
