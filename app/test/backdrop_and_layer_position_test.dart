import 'dart:io';
import 'dart:typed_data';

import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/main.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  testWidgets(
    'the Fill alpha backdrop is set from the chip and Undo takes it back',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync('bedabelizer-backdrop-');
      final image = File('${root.path}/a.png')..writeAsBytesSync(_png(8, 4));
      tester.view.physicalSize = const Size(1100, 720);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
      await tester.pumpWidget(
        BeDabelizerApp(engine: FfiEngine(background: false)),
      );
      await _until(tester, find.text('Add an operation to start.'));
      await tester.enterText(
        find.widgetWithText(TextField, 'Image path'),
        image.path,
      );
      await _until(tester, find.textContaining('8×4'));
      await _add(tester, 'flip horizontal', 'Flip horizontal');
      await _until(tester, find.byKey(const Key('alpha-backdrop')));

      Future<String?> backdrop() async =>
          (await engine.call({'op': 'state'}))['state']['alpha_backdrop']
              as String?;
      expect(await backdrop(), isNull);

      await tester.tap(find.byKey(const Key('alpha-backdrop')));
      await _until(tester, find.byKey(const Key('alpha-backdrop-color')));
      expect(await backdrop(), '#ffffffff');

      // Undo takes it back, and the chip follows.
      await tester.tap(find.byTooltip('Undo'));
      await _until(
        tester,
        find.byKey(const Key('alpha-backdrop-color')),
        present: false,
      );
      expect(await backdrop(), isNull);

      // Redo puts it back.
      await tester.tap(find.byTooltip('Redo'));
      await _until(tester, find.byKey(const Key('alpha-backdrop-color')));
      expect(await backdrop(), '#ffffffff');
      root.deleteSync(recursive: true);
    },
  );

  testWidgets('Create layer offers a Position and keeps what was chosen', (
    tester,
  ) async {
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
    await _add(tester, 'create layer', 'Create layer');

    await tester.tap(find.byTooltip('Options').last);
    await _until(tester, find.text('Apply'));
    expect(find.text('Position'), findsOneWidget);
    expect(find.text('above'), findsWidgets, reason: 'above is the default');
    await tester.tap(find.text('above').last);
    await tester.pump(const Duration(milliseconds: 400));
    await tester.tap(find.text('behind').last);
    await tester.pump(const Duration(milliseconds: 400));
    await tester.tap(find.text('Apply'));
    await _until(tester, find.text('Apply'), present: false);

    final state = await engine.call({'op': 'state'});
    final line = (state['state']['lines'] as List).last as Map;
    expect(line['fn'], 'create_layer');
    expect(line['params']['position'], 'behind');
    expect(state['state']['alerts'], isEmpty);
  });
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

List<int> _png(int w, int h) {
  final raw = BytesBuilder();
  for (var y = 0; y < h; y++) {
    raw.addByte(0);
    raw.add(List.filled(w * 4, 128));
  }
  List<int> u32(int v) => [
    (v >> 24) & 255,
    (v >> 16) & 255,
    (v >> 8) & 255,
    v & 255,
  ];
  int crc(List<int> d) {
    var c = 0xffffffff;
    for (final b in d) {
      c ^= b;
      for (var k = 0; k < 8; k++) {
        c = ((c & 1) != 0 ? (0xedb88320 ^ (c >> 1)) : (c >> 1)) & 0xffffffff;
      }
    }
    return (c ^ 0xffffffff) & 0xffffffff;
  }

  List<int> chunk(String t, List<int> d) => [
    ...u32(d.length),
    ...t.codeUnits,
    ...d,
    ...u32(crc([...t.codeUnits, ...d])),
  ];
  return [
    0x89,
    0x50,
    0x4e,
    0x47,
    0x0d,
    0x0a,
    0x1a,
    0x0a,
    ...chunk('IHDR', [...u32(w), ...u32(h), 8, 6, 0, 0, 0]),
    ...chunk('IDAT', ZLibEncoder().convert(raw.toBytes())),
    ...chunk('IEND', const []),
  ];
}
