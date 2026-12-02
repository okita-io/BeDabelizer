import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/main.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  testWidgets(
    'an operation takes the color set above, and choosing its own color overrides it',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      tester.view.physicalSize = const Size(1100, 720);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
      await tester.pumpWidget(
        BeDabelizerApp(engine: FfiEngine(background: false)),
      );
      await _until(tester, find.text('Add an operation to start.'));

      await _add(tester, 'color preset', 'Color preset');
      await _add(tester, 'colorize', 'Colorize');
      // The line says where its color comes from.
      await _until(tester, find.textContaining('color from Color preset'));

      // The options say so too, and the switch is there, off.
      await tester.tap(find.byTooltip('Options').last);
      await _until(tester, find.text('Apply'));
      expect(find.text('Override set color'), findsOneWidget);
      expect(
        find.byKey(const Key('set-color-color')),
        findsOneWidget,
        reason: 'the dialog says a color line above is used',
      );
      expect(
        tester
            .widget<SwitchListTile>(
              find.widgetWithText(SwitchListTile, 'Override set color'),
            )
            .value,
        isFalse,
      );

      // Choosing a color of its own turns the override on.
      await tester.enterText(find.byKey(const Key('color-color')), '#0000ffff');
      await tester.pump();
      expect(
        tester
            .widget<SwitchListTile>(
              find.widgetWithText(SwitchListTile, 'Override set color'),
            )
            .value,
        isTrue,
      );
      expect(find.byKey(const Key('set-color-color')), findsNothing);
      await tester.tap(find.text('Apply'));
      await _until(tester, find.text('Apply'), present: false);
      final state = await engine.call({'op': 'state'});
      final lines = (state['state']['lines'] as List).cast<Map>();
      expect(lines.last['params']['override_color'], true);
      expect(lines.last['params']['color'], '#0000ffff');
      // An overriding line no longer shows a source for its color.
      expect(lines.last['fed_by'], anyOf(isNull, isNot(contains('color'))));

      // The switch is on every operation with a color of its own, and not on others.
      final catalog = (await engine.call({'op': 'catalog'}))['catalog'] as List;
      Map<String, dynamic> spec(String id) =>
          catalog.cast<Map<String, dynamic>>().firstWhere((s) => s['id'] == id);
      bool has(String id) => (spec(id)['params'] as List).any(
        (p) => (p as Map)['key'] == 'override_color',
      );
      expect(has('colorize'), isTrue);
      expect(has('fill_selected_color'), isTrue);
      expect(has('select_color_range'), isTrue);
      expect(has('extend_px'), isTrue);
      expect(has('invert_color'), isFalse);
    },
  );
}

Future<void> _add(WidgetTester tester, String query, String name) async {
  await tester.tap(find.byKey(const Key('add-operation')));
  await _until(tester, find.byKey(const Key('catalog-search')));
  await tester.enterText(find.byKey(const Key('catalog-search')), query);
  await tester.pump();
  await tester.tap(find.text(name).last);
  await _until(tester, find.text('Add operation'), present: false);
}

Future<void> _until(
  WidgetTester tester,
  Finder finder, {
  bool present = true,
}) async {
  for (var i = 0; i < 60; i++) {
    await tester.pump(const Duration(milliseconds: 50));
    if (finder.evaluate().isNotEmpty == present) {
      return;
    }
  }
  fail('timed out waiting for $finder');
}
