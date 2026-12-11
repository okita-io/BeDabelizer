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
  testWidgets(
    'toolbar, stack rows, buttons and preview carry semantics labels',
    (tester) async {
      final handle = tester.ensureSemantics();
      final root = await _setup(tester);
      addTearDown(() => root.deleteSync(recursive: true));
      final image = File('${root.path}/goblin.png')
        ..writeAsBytesSync(_pngBytes);
      await tester.enterText(
        find.widgetWithText(TextField, 'Image path'),
        image.path,
      );
      await _until(tester, find.byKey(const Key('preview-title')));
      await tester.tap(find.byKey(const Key('add-operation')));
      await _until(tester, find.byKey(const Key('catalog-search')));
      await tester.enterText(find.byKey(const Key('catalog-search')), 'flip');
      await tester.pump();
      await tester.tap(find.text('Flip horizontal'));
      await _until(tester, find.byTooltip('Move up'));

      expect(find.bySemanticsLabel('Toolbar'), findsOneWidget);
      expect(
        find.bySemanticsLabel(RegExp(r'^Operation stack, 1')),
        findsOneWidget,
      );
      expect(
        find.bySemanticsLabel(RegExp(r'^1\. Flip horizontal, on')),
        findsOneWidget,
      );
      expect(find.bySemanticsLabel(RegExp(r'^Preview: ')), findsOneWidget);
      expect(find.bySemanticsLabel('Image path'), findsWidgets);
      for (final tip in [
        'Undo',
        'Redo',
        'Add operation',
        'Move up',
        'Options',
      ]) {
        expect(find.byTooltip(tip), findsWidgets, reason: tip);
      }
      handle.dispose();
    },
  );
}
