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
    'the Image path field flags bad paths and returns to the loaded one',
    (tester) async {
      final root = await _setup(tester);
      addTearDown(() => root.deleteSync(recursive: true));
      final image = File('${root.path}/goblin-axe.png')
        ..writeAsBytesSync(_pngBytes);
      final field = find.widgetWithText(TextField, 'Image path');
      await tester.enterText(field, image.path);
      await _until(tester, find.textContaining('4×2'));
      expect(find.textContaining('File not found'), findsNothing);

      // A typo: flagged, and nothing else changes.
      final typo = '${root.path}/goblin-xaxe.png';
      await tester.enterText(find.widgetWithText(TextField, image.path), typo);
      await tester.pump();
      expect(find.textContaining('File not found'), findsOneWidget);

      // A folder is not a file.
      await tester.enterText(find.widgetWithText(TextField, typo), root.path);
      await tester.pump();
      expect(find.text('Not a file'), findsOneWidget);

      // Typing the loaded path again opens it, shows it, and clears the error.
      await tester.enterText(
        find.widgetWithText(TextField, root.path),
        image.path,
      );
      await _until(tester, find.textContaining('4×2'));
      expect(find.text('Not a file'), findsNothing);
      expect(find.textContaining('File not found'), findsNothing);
      expect(find.widgetWithText(TextField, image.path), findsOneWidget);
    },
  );
}
