import 'dart:io';

import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/main.dart';

import 'qol_png.dart';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';

Future<void> _until(WidgetTester tester, Finder finder) async {
  for (var i = 0; i < 60; i++) {
    await tester.pump(const Duration(milliseconds: 50));
    if (finder.evaluate().isNotEmpty) {
      return;
    }
  }
  fail('timed out waiting for $finder');
}

final _pngBytes = qolPng(4, 2, [9, 9, 9]);

Future<Directory> _setup(WidgetTester tester) async {
  final engine = FfiEngine(background: false);
  await engine.call({'op': 'new'});
  await engine.call({'op': 'close_image'});
  tester.view.physicalSize = const Size(1100, 720);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.resetPhysicalSize);
  addTearDown(tester.view.resetDevicePixelRatio);
  await tester.pumpWidget(BeDabelizerApp(engine: FfiEngine(background: false)));
  await _until(tester, find.text('Add an operation to start.'));
  return Directory.systemTemp.createTempSync('bedabelizer-qol-');
}

void main() {
  testWidgets('a long path and caption keep the preview header on one line', (
    tester,
  ) async {
    final root = await _setup(tester);
    addTearDown(() => root.deleteSync(recursive: true));
    final name = '${'a_rather_long_file_name_' * 6}.png';
    final image = File('${root.path}/$name')..writeAsBytesSync(_pngBytes);
    await tester.enterText(
      find.widgetWithText(TextField, 'Image path'),
      image.path,
    );
    await _until(tester, find.byKey(const Key('preview-title')));

    final field = find.widgetWithText(TextField, image.path);
    expect(tester.widget<TextField>(field).maxLines, 1);
    final title = tester.widget<Text>(find.byKey(const Key('preview-title')));
    expect(title.maxLines, 1);
    expect(title.overflow, TextOverflow.ellipsis);
    expect(
      tester.getSize(find.byKey(const Key('preview-title'))).height,
      lessThan(30),
    );
    // The full text stays reachable in tooltips.
    final tips = find
        .byType(Tooltip)
        .evaluate()
        .map((e) => (e.widget as Tooltip).message)
        .whereType<String>();
    expect(tips.where((m) => m == image.path), isNotEmpty);
    expect(
      tips.where((m) => m.contains(name) && m.contains('4×2')),
      isNotEmpty,
    );
  });
}
