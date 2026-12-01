import 'dart:io';
import 'dart:typed_data';

import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/main.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  testWidgets('a line missing newer settings still applies from its dialog', (
    tester,
  ) async {
    final engine = FfiEngine(background: false);
    await engine.call({'op': 'new'});
    final inserted = await engine.call({
      'op': 'insert',
      'fn': 'select_ellipse_px',
    });
    final id = (inserted['state']['lines'] as List).last['id'];
    // The way a stack saved before a setting existed looks: only the old keys.
    await engine.call({
      'op': 'params',
      'id': id,
      'params': {'angle': 0.0},
    });
    tester.view.physicalSize = const Size(1100, 720);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      BeDabelizerApp(engine: FfiEngine(background: false)),
    );
    await _until(tester, find.byTooltip('Options'));
    await tester.tap(find.byTooltip('Options').last);
    await _until(tester, find.text('Apply'));
    await tester.enterText(
      find.widgetWithText(TextFormField, 'Radius X'),
      '10',
    );
    await tester.tap(find.text('Apply'));
    await tester.pump(const Duration(milliseconds: 200));
    expect(find.text('Apply'), findsNothing);
  });

  _cancelTest();
  testWidgets('typed whole numbers are accepted in ellipse settings', (
    tester,
  ) async {
    final engine = FfiEngine(background: false);
    await engine.call({'op': 'new'});
    tester.view.physicalSize = const Size(1100, 720);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      BeDabelizerApp(engine: FfiEngine(background: false)),
    );
    await _until(tester, find.text('Add an operation to start.'));
    for (final name in [
      'Select ellipse (pixels)',
      'Select ellipse (percent)',
      'Select box (ellipse)',
    ]) {
      await tester.tap(find.byKey(const Key('add-operation')));
      await _until(tester, find.byKey(const Key('catalog-search')));
      await tester.enterText(find.byKey(const Key('catalog-search')), name);
      await tester.pump();
      await tester.tap(find.text(name).last);
      await _until(tester, find.text('Add operation'), present: false);
      await tester.tap(find.byTooltip('Options').last);
      await _until(tester, find.text('Apply'));
      for (final field in find.byType(TextFormField).evaluate().toList()) {
        await tester.enterText(find.byWidget(field.widget), '10');
      }
      await tester.tap(find.text('Apply'));
      await tester.pump(const Duration(milliseconds: 200));
      expect(find.textContaining('needs numbers'), findsNothing, reason: name);
      expect(find.textContaining('must be'), findsNothing, reason: name);
      expect(find.text('Apply'), findsNothing, reason: name);
    }
  });
}

void _cancelTest() {
  testWidgets('Cancel leaves the preview where it was', (tester) async {
    final engine = FfiEngine(background: false);
    await engine.call({'op': 'new'});
    final root = Directory.systemTemp.createTempSync('bedabelizer-cancel-');
    final file = File('${root.path}/a.png')..writeAsBytesSync(_png(40, 30));
    tester.view.physicalSize = const Size(1100, 720);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      BeDabelizerApp(engine: FfiEngine(background: false)),
    );
    await _until(tester, find.text('Add an operation to start.'));
    await engine.call({
      'op': 'open_image',
      'path': file.path,
      'quality': 'full',
    });
    for (final name in [
      'Select ellipse (pixels)',
      'Select ellipse (percent)',
      'Crop (pixels)',
    ]) {
      await tester.tap(find.byKey(const Key('add-operation')));
      await _until(tester, find.byKey(const Key('catalog-search')));
      await tester.enterText(find.byKey(const Key('catalog-search')), name);
      await tester.pump();
      await tester.tap(find.text(name).last);
      await _until(tester, find.text('Add operation'), present: false);
      await tester.pump(const Duration(milliseconds: 500));
      final viewer = find.byType(InteractiveViewer);
      final before = tester.getRect(viewer);
      final inner = find.descendant(of: viewer, matching: find.byType(Image));
      final at = inner.evaluate().isEmpty
          ? null
          : tester.getTopLeft(inner.first);
      await tester.tap(find.byTooltip('Options').last);
      await _until(tester, find.text('Apply'));
      await tester.tap(find.text('Cancel'));
      await _until(tester, find.text('Apply'), present: false);
      await tester.pump(const Duration(milliseconds: 500));
      expect(tester.getRect(viewer), before, reason: name);
      if (at != null) {
        expect(tester.getTopLeft(inner.first), at, reason: name);
      }
    }
  });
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
