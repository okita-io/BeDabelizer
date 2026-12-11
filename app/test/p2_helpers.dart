import 'dart:io';

import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/main.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'qol_png.dart';

/// Pump until [finder] matches, or fail.
Future<void> until(WidgetTester tester, Finder finder) async {
  for (var i = 0; i < 60; i++) {
    await tester.pump(const Duration(milliseconds: 50));
    if (finder.evaluate().isNotEmpty) {
      return;
    }
  }
  fail('timed out waiting for $finder');
}

/// Start the app on an empty stack in a 1100x720 window. Returns a temp folder.
Future<Directory> startApp(WidgetTester tester) async {
  final engine = FfiEngine(background: false);
  await engine.call({'op': 'new'});
  await engine.call({'op': 'close_image'});
  tester.view.physicalSize = const Size(1100, 720);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.resetPhysicalSize);
  addTearDown(tester.view.resetDevicePixelRatio);
  await tester.pumpWidget(BeDabelizerApp(engine: FfiEngine(background: false)));
  await until(tester, find.text('Add an operation to start.'));
  final root = Directory.systemTemp.createTempSync('bedabelizer-p2-');
  addTearDown(() => root.deleteSync(recursive: true));
  return root;
}

/// Write a small PNG into [root] and open it through the image path field.
Future<File> openImage(
  WidgetTester tester,
  Directory root, {
  String name = 'a.png',
  int width = 4,
  int height = 2,
}) async {
  final image = File('${root.path}/$name')
    ..writeAsBytesSync(qolPng(width, height, [9, 9, 9]));
  await tester.enterText(
    find.widgetWithText(TextField, 'Image path'),
    image.path,
  );
  await until(tester, find.byKey(const Key('preview-title')));
  return image;
}

/// Add the operation named [name] through the Add operation dialog.
Future<void> addOperation(
  WidgetTester tester,
  String query,
  String name,
) async {
  await tester.tap(find.byKey(const Key('add-operation')));
  await until(tester, find.byKey(const Key('catalog-search')));
  await tester.enterText(find.byKey(const Key('catalog-search')), query);
  await tester.pump();
  await tester.tap(find.text(name).first);
  await until(tester, find.byTooltip('Move up'));
}
