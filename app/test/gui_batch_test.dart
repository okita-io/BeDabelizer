import 'dart:io';
import 'dart:typed_data';

import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/main.dart';
import 'package:file_selector_platform_interface/file_selector_platform_interface.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  testWidgets('the window runs a real folder batch through the engine', (
    tester,
  ) async {
    final root = Directory.systemTemp.createTempSync('bedabelizer-gui-flow-');
    final input = Directory('${root.path}/in')..createSync();
    final output = Directory('${root.path}/out')..createSync();
    final source = File('${input.path}/photo.png');
    source.writeAsBytesSync(_png(4, 2, [200, 10, 10]));

    tester.view.physicalSize = const Size(1100, 720);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      BeDabelizerApp(engine: FfiEngine(background: false)),
    );
    await _until(tester, find.text('Add an operation to start.'));

    await tester.enterText(
      find.widgetWithText(TextField, 'Input path'),
      input.path,
    );
    await tester.pump();
    await tester.enterText(
      find.widgetWithText(TextField, 'Output path'),
      output.path,
    );
    await tester.pump();

    await _add(tester, 'resize');
    await tester.tap(find.text('Resize (percent)').last);
    await _until(tester, find.textContaining('percent 100'));

    await tester.tap(find.byTooltip('Options'));
    await _until(tester, find.text('Apply'));
    await tester.enterText(find.widgetWithText(TextFormField, 'Percent'), '50');
    await tester.tap(find.text('Apply'));
    await _until(tester, find.textContaining('percent 50'));

    await tester.tap(find.byType(Checkbox).first);
    await _until(
      tester,
      find.byWidgetPredicate(
        (widget) => widget is Checkbox && widget.value == false,
      ),
    );
    await tester.tap(find.byType(Checkbox).first);
    await _until(
      tester,
      find.byWidgetPredicate(
        (widget) => widget is Checkbox && widget.value == true,
      ),
    );

    await _add(tester, 'flip');
    await tester.tap(find.text('Flip horizontal'));
    await _until(tester, find.text('Flip horizontal'));
    await tester.tap(find.byKey(const Key('remove-operation')));
    await _until(tester, find.text('Flip horizontal'), present: false);

    await _add(tester, 'format');
    await tester.tap(find.text('Set format'));
    await _until(tester, find.text('Set format'));

    await _add(tester, 'save');
    await tester.tap(find.text('Save').last);
    await _until(tester, find.text('Save'));

    await tester.enterText(
      find.widgetWithText(TextField, 'Image path'),
      source.path,
    );
    await _until(tester, find.textContaining('2×1 from 4×2'));

    expect(
      tester.widget<FilledButton>(find.byKey(const Key('run-batch'))).onPressed,
      isNotNull,
    );
    await tester.tap(find.byKey(const Key('run-batch')));
    await _until(tester, find.text('Batch report'));

    final written = File('${output.path}/photo.png');
    expect(written.existsSync(), isTrue);
    final header = written.readAsBytesSync().sublist(0, 24);
    expect(header[0], 0x89);
    final width =
        (header[16] << 24) |
        (header[17] << 16) |
        (header[18] << 8) |
        header[19];
    final height =
        (header[20] << 24) |
        (header[21] << 16) |
        (header[22] << 8) |
        header[23];
    expect(width, 2);
    expect(height, 1);

    await tester.tap(find.text('Close'));
    await tester.pump();

    final stackPath = '${root.path}/web.bdstack';
    FileSelectorPlatform.instance = _Files(stackPath);
    await tester.tap(find.text('Save stack'));
    await _untilFile(tester, File(stackPath));
    expect(File(stackPath).readAsStringSync(), contains('resize_pct'));

    await tester.tap(find.text('New'));
    await _until(tester, find.text('Add an operation to start.'));
    await tester.tap(find.text('Open stack'));
    await _until(tester, find.text('Resize (percent)'));
    expect(find.textContaining('percent 50'), findsOneWidget);

    root.deleteSync(recursive: true);
  });

  testWidgets('dropping an image on the window previews it through the stack', (
    tester,
  ) async {
    // The engine keeps one document for the whole process, so start from a clean one.
    final engine = FfiEngine(background: false);
    await engine.call({'op': 'new'});
    await engine.call({'op': 'close_image'});
    final root = Directory.systemTemp.createTempSync('bedabelizer-drop-');
    final dropped = File('${root.path}/dropped.png')
      ..writeAsBytesSync(_png(8, 4, [10, 120, 200]));
    final notAnImage = File('${root.path}/notes.txt')
      ..writeAsStringSync('hello');

    tester.view.physicalSize = const Size(1100, 720);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      BeDabelizerApp(engine: FfiEngine(background: false)),
    );
    await _until(tester, find.text('Add an operation to start.'));

    // A stack that halves the picture, so the effect is visible in the size.
    await _add(tester, 'resize');
    await tester.tap(find.text('Resize (percent)').last);
    await _until(tester, find.textContaining('percent 100'));
    await tester.tap(find.byTooltip('Options'));
    await _until(tester, find.text('Apply'));
    await tester.enterText(find.widgetWithText(TextFormField, 'Percent'), '50');
    await tester.tap(find.text('Apply'));
    await _until(tester, find.textContaining('percent 50'));
    expect(
      find.text('Open an image to preview the selected line.'),
      findsOneWidget,
    );

    // While the file is over the window, the window says it will take it.
    await dragFiles(tester, [dropped.path], release: false);
    expect(find.byKey(const Key('drop-overlay')), findsOneWidget);

    await dragFiles(tester, [dropped.path], enter: false);
    expect(
      find.byKey(const Key('drop-overlay')),
      findsNothing,
      reason: 'the hint goes away on release',
    );
    await _until(tester, find.textContaining('4×2 from 8×4'));
    expect(
      _title(tester),
      contains('dropped.png'),
      reason: 'the title above the preview names the image',
    );
    expect(
      find.text('Open an image to preview the selected line.'),
      findsNothing,
    );
    expect(
      find.widgetWithText(TextField, dropped.path),
      findsOneWidget,
      reason: 'the path field shows what was dropped',
    );

    // A file that is not an image is refused with a message and leaves the preview alone.
    await dragFiles(tester, [notAnImage.path]);
    await _until(tester, find.textContaining('Drop an image file'));
    expect(find.textContaining('4×2 from 8×4'), findsOneWidget);

    // A folder becomes the batch input.
    await dragFiles(tester, [root.path]);
    await tester.pump();
    expect(find.widgetWithText(TextField, root.path), findsOneWidget);

    root.deleteSync(recursive: true);
  });

  testWidgets(
    'opening an image with the button updates the path field and the title',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync('bedabelizer-open-');
      final picked = File('${root.path}/picked.png')
        ..writeAsBytesSync(_png(6, 6, [200, 30, 30]));

      tester.view.physicalSize = const Size(1100, 720);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
      await tester.pumpWidget(
        BeDabelizerApp(engine: FfiEngine(background: false)),
      );
      await _until(tester, find.text('Add an operation to start.'));
      expect(find.byKey(const Key('preview-title')), findsNothing);

      FileSelectorPlatform.instance = _Files(picked.path);
      await tester.tap(find.text('Open image'));
      await _until(tester, find.textContaining('6×6 from 6×6'));
      expect(
        find.widgetWithText(TextField, picked.path),
        findsOneWidget,
        reason: 'the field shows the opened image',
      );
      expect(
        _title(tester),
        contains('picked.png'),
        reason: 'the title above the preview names the image',
      );

      // The document moves to another image from outside the window (an agent, say). The next
      // refresh of the window's state shows the new name.
      final other = File('${root.path}/other.png')
        ..writeAsBytesSync(_png(4, 4, [30, 200, 30]));
      await engine.call({'op': 'open_image', 'path': other.path});
      await tester.tap(find.byTooltip('Undo'));
      await _until(tester, find.textContaining('other.png'));
      expect(find.widgetWithText(TextField, other.path), findsOneWidget);

      // Typing is not overwritten by a rebuild that leaves the image alone.
      await tester.enterText(
        find.widgetWithText(TextField, 'Image path'),
        '${root.path}/typing-in-progress',
      );
      await tester.pump();
      await tester.tap(find.byTooltip('Redo'));
      await tester.pump(const Duration(milliseconds: 200));
      expect(
        find.widgetWithText(TextField, '${root.path}/typing-in-progress'),
        findsOneWidget,
      );

      root.deleteSync(recursive: true);
    },
  );
}

/// Acts as the operating system dragging files over the window and letting go. The
/// `desktop_drop` plugin reports a drag with these channel calls.
Future<void> dragFiles(
  WidgetTester tester,
  List<String> paths, {
  bool enter = true,
  bool release = true,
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
    await send('entered', [400.0, 300.0]);
    await tester.pump();
  }
  if (release) {
    await send('performOperation', paths);
    await tester.pump();
  }
}

class _Files extends FileSelectorPlatform {
  _Files(this.path);

  final String path;

  @override
  Future<XFile?> openFile({
    List<XTypeGroup>? acceptedTypeGroups,
    String? initialDirectory,
    String? confirmButtonText,
  }) async {
    return XFile(path);
  }

  @override
  Future<FileSaveLocation?> getSaveLocation({
    List<XTypeGroup>? acceptedTypeGroups,
    SaveDialogOptions options = const SaveDialogOptions(),
  }) async {
    return FileSaveLocation(path);
  }
}

Future<void> _add(WidgetTester tester, String query) async {
  await tester.tap(find.byKey(const Key('add-operation')));
  await _until(tester, find.byKey(const Key('catalog-search')));
  await tester.enterText(find.byKey(const Key('catalog-search')), query);
  await tester.pump();
}

Future<void> _untilFile(WidgetTester tester, File file) async {
  for (var i = 0; i < 40; i++) {
    await tester.pump(const Duration(milliseconds: 50));
    if (file.existsSync()) {
      return;
    }
  }
  fail('timed out waiting for ${file.path}');
}

Future<void> _until(
  WidgetTester tester,
  Finder finder, {
  bool present = true,
}) async {
  for (var i = 0; i < 40; i++) {
    await tester.pump(const Duration(milliseconds: 50));
    final found = finder.evaluate().isNotEmpty;
    if (found == present) {
      return;
    }
  }
  final texts = find.byType(Text).evaluate().map((element) {
    final widget = element.widget;
    return widget is Text ? widget.data : null;
  }).whereType<String>();
  fail('timed out waiting for $finder\nvisible text: ${texts.join(' | ')}');
}

List<int> _png(int width, int height, List<int> rgb) {
  final raw = BytesBuilder();
  for (var y = 0; y < height; y++) {
    raw.addByte(0);
    for (var x = 0; x < width; x++) {
      raw.add(rgb);
    }
  }
  final compressed = ZLibEncoder().convert(raw.toBytes());
  final bytes = BytesBuilder();
  bytes.add([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  bytes.add(_chunk('IHDR', [..._u32(width), ..._u32(height), 8, 2, 0, 0, 0]));
  bytes.add(_chunk('IDAT', compressed));
  bytes.add(_chunk('IEND', const []));
  return bytes.toBytes();
}

List<int> _chunk(String tag, List<int> data) {
  final type = tag.codeUnits;
  return [
    ..._u32(data.length),
    ...type,
    ...data,
    ..._u32(_crc([...type, ...data])),
  ];
}

List<int> _u32(int value) => [
  (value >> 24) & 0xff,
  (value >> 16) & 0xff,
  (value >> 8) & 0xff,
  value & 0xff,
];

int _crc(List<int> data) {
  var crc = 0xffffffff;
  for (final byte in data) {
    crc ^= byte;
    for (var bit = 0; bit < 8; bit++) {
      crc =
          ((crc & 1) != 0 ? (0xedb88320 ^ (crc >> 1)) : (crc >> 1)) &
          0xffffffff;
    }
  }
  return (crc ^ 0xffffffff) & 0xffffffff;
}

/// The text of the title above the preview.
String _title(WidgetTester tester) =>
    tester.widget<Text>(find.byKey(const Key('preview-title'))).data ?? '';
