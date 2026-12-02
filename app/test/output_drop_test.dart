import 'dart:io';
import 'dart:typed_data';

import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/main.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  testWidgets('a folder dropped on the Output path field sets the output', (
    tester,
  ) async {
    final engine = FfiEngine(background: false);
    await engine.call({'op': 'new'});
    await engine.call({'op': 'close_image'});
    final root = Directory.systemTemp.createTempSync('bedabelizer-out-drop-');
    final results = Directory('${root.path}/results')..createSync();
    // A folder with an image in it: dropped on the window it would open as the input.
    final withImages = Directory('${root.path}/with-images')..createSync();
    File('${withImages.path}/a.png').writeAsBytesSync(_png(2, 2));
    final note = File('${results.path}/note.txt')..writeAsStringSync('x');

    tester.view.physicalSize = const Size(1100, 720);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      BeDabelizerApp(engine: FfiEngine(background: false)),
    );
    await _until(tester, find.text('Add an operation to start.'));
    final field = tester.getCenter(
      find.widgetWithText(TextField, 'Output path'),
    );

    // Hovering over the field says what a drop there will do.
    await _drag(tester, [results.path], at: field, release: false);
    expect(
      find.text('Drop to save the processed images in this folder'),
      findsOneWidget,
    );
    await _drag(tester, [results.path], enter: false);
    await _until(tester, find.widgetWithText(TextField, results.path));

    // A folder full of images still only sets the output. It is not opened as the input.
    await _drag(tester, [withImages.path], at: field);
    await _until(tester, find.widgetWithText(TextField, withImages.path));
    expect(
      find.widgetWithText(TextField, 'Input path'),
      findsOneWidget,
      reason: 'the input field is still empty',
    );
    expect(
      tester
          .widget<TextField>(find.widgetWithText(TextField, 'Input path'))
          .controller
          ?.text,
      '',
    );
    expect(
      find.textContaining('(1/1)'),
      findsNothing,
      reason: 'nothing opened',
    );

    // A file makes its own folder the output.
    await _drag(tester, [note.path], at: field);
    await _until(tester, find.widgetWithText(TextField, results.path));

    // The same folder dropped elsewhere on the window is still handled as before.
    await _drag(tester, [withImages.path]);
    await _until(tester, find.textContaining('a.png'));
    expect(
      tester
          .widget<TextField>(find.widgetWithText(TextField, 'Output path'))
          .controller
          ?.text,
      results.path,
      reason: 'the output is left alone',
    );
    root.deleteSync(recursive: true);
  });
}

Future<void> _drag(
  WidgetTester tester,
  List<String> paths, {
  bool enter = true,
  bool release = true,
  Offset at = const Offset(400, 300),
}) async {
  const codec = StandardMethodCodec();
  final messenger = tester.binding.defaultBinaryMessenger;
  Future<void> send(String method, Object? arguments) =>
      messenger.handlePlatformMessage(
        'desktop_drop',
        codec.encodeMethodCall(MethodCall(method, arguments)),
        (_) {},
      );
  if (enter) {
    await send('entered', [at.dx, at.dy]);
    await tester.pump();
  }
  if (release) {
    await send('performOperation', paths);
    await tester.pump();
  }
}

Future<void> _until(WidgetTester tester, Finder finder) async {
  for (var i = 0; i < 60; i++) {
    await tester.pump(const Duration(milliseconds: 50));
    if (finder.evaluate().isNotEmpty) {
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
