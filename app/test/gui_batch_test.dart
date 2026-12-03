import 'dart:io';
import 'dart:typed_data';

import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/eyedropper.dart';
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
    // Cancelling the question writes nothing.
    await tester.tap(find.byKey(const Key('run-batch')));
    await _until(tester, find.byKey(const Key('run-cancel')));
    await tester.tap(find.byKey(const Key('run-cancel')));
    await _until(tester, find.byKey(const Key('run-cancel')), present: false);
    expect(File('${output.path}/photo.png').existsSync(), isFalse);
    await tester.tap(find.byKey(const Key('run-batch')));
    await _until(tester, find.byKey(const Key('run-confirm')));
    await tester.tap(find.byKey(const Key('run-confirm')));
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

  testWidgets('the catalog tags the operations that can run on the GPU', (
    tester,
  ) async {
    // The engine keeps one document for the whole process, so start from a clean one.
    final engine = FfiEngine(background: false);
    await engine.call({'op': 'new'});
    await engine.call({'op': 'close_image'});
    await tester.pumpWidget(
      BeDabelizerApp(engine: FfiEngine(background: false)),
    );
    await _until(tester, find.text('Add an operation to start.'));
    await _add(tester, 'blur (');
    await _until(tester, find.byKey(const Key('gpu-tag-blur_gauss')));
    expect(find.byKey(const Key('gpu-tag-blur_box')), findsOneWidget);
    expect(
      find.byKey(const Key('gpu-tag-blur_motion')),
      findsNothing,
      reason: 'motion blur stays on the CPU',
    );
    await tester.tapAt(const Offset(5, 5));
    await tester.pump();
  });

  testWidgets(
    'a pasted picture opens in the preview and Save image keeps the edited result',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync('bedabelizer-paste-');
      // The clipboard, as the pasteboard plugin reports it.
      Uint8List? clipboard;
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        const MethodChannel('pasteboard'),
        (call) async => switch (call.method) {
          'files' => <String>[],
          'image' => () {
            final result = _clipboardImage(root, clipboard);
            // TEMPORARY DEBUG
            // ignore: avoid_print
            print(
              'DEBUG pasteboard image -> ${result.runtimeType} '
              '${result is String
                  ? '$result exists=${File(result).existsSync()}'
                  : result == null
                  ? 'null'
                  : 'len=${(result as Uint8List).length}'}',
            );
            return result;
          }(),
          _ => null,
        },
      );
      addTearDown(
        () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
          const MethodChannel('pasteboard'),
          null,
        ),
      );
      tester.view.physicalSize = const Size(1100, 720);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
      await tester.pumpWidget(
        BeDabelizerApp(engine: FfiEngine(background: false)),
      );
      await _until(tester, find.text('Add an operation to start.'));
      expect(
        tester
            .widget<OutlinedButton>(find.byKey(const Key('save-image')))
            .onPressed,
        isNull,
        reason: 'nothing to save before an image is open',
      );

      // An empty clipboard says so.
      await tester.tap(find.byKey(const Key('paste-image')));
      await _until(tester, find.text('The clipboard has no image to paste.'));

      clipboard = Uint8List.fromList(_png(6, 3, [200, 40, 10]));
      if (Platform.isWindows) {
        // The simulated Ctrl+V did not reach the window on the Windows runner, so the
        // button stands in there. macOS and Linux still press the shortcut.
        await tester.tap(find.byKey(const Key('paste-image')));
      } else {
        final paste = Platform.isMacOS
            ? LogicalKeyboardKey.metaLeft
            : LogicalKeyboardKey.controlLeft;
        await tester.sendKeyDownEvent(paste);
        await tester.sendKeyEvent(LogicalKeyboardKey.keyV);
        await tester.sendKeyUpEvent(paste);
      }
      // TEMPORARY DEBUG
      await tester.pump(const Duration(seconds: 2));
      final pasteFolder = Directory(
        '${Directory.systemTemp.path}/bedabelizer-paste',
      );
      // ignore: avoid_print
      print(
        'DEBUG after paste: folder exists=${pasteFolder.existsSync()} '
        'files=${pasteFolder.existsSync() ? pasteFolder.listSync().map((e) => e.path).toList() : []} '
        'state image=${(await engine.call({'op': 'state'}))['state']['image']} '
        'texts=${find.byType(Text).evaluate().map((e) => (e.widget as Text).data).whereType<String>().where((t) => t.contains('clipboard') || t.contains('×') || t.contains('pasted') || t.contains('could')).toList()}',
      );
      await _until(tester, find.textContaining('6×3 from 6×3'));
      expect(find.textContaining('pasted-'), findsWidgets);
      expect(
        find.textContaining('use Save image'),
        findsOneWidget,
        reason: 'with no folder, the bar points at Save image instead of Run',
      );

      await _add(tester, 'invert (color');
      await tester.tap(find.text('Invert (color only)').last);
      await _until(tester, find.textContaining('Invert (color only)'));

      final saved = File('${root.path}/kept.png');
      FileSelectorPlatform.instance = _Files(saved.path);
      await tester.tap(find.byKey(const Key('save-image')));
      await _untilFile(tester, saved);
      await _until(tester, find.byKey(const Key('saved-image')));
      final image = decodePng(saved.readAsBytesSync())!;
      expect((image.width, image.height), (6, 3));
      expect(image.colorAt(1, 1), const Color(0xff37d7f5), reason: 'inverted');

      await engine.call({'op': 'new'});
      root.deleteSync(recursive: true);
    },
  );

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
      find.text('Open, drop or paste an image to preview the selected line.'),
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
      find.text('Open, drop or paste an image to preview the selected line.'),
      findsNothing,
    );
    expect(
      find.widgetWithText(TextField, dropped.path),
      findsOneWidget,
      reason: 'the path field shows what was dropped',
    );

    // A file that is not an image is refused with a message and leaves the preview alone.
    await dragFiles(tester, [notAnImage.path]);
    await _until(tester, find.textContaining('Drop an image or a video'));
    expect(find.textContaining('4×2 from 8×4'), findsOneWidget);

    // A folder becomes the batch input.
    await dragFiles(tester, [root.path]);
    await _until(tester, find.widgetWithText(TextField, root.path));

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

  testWidgets(
    'opening a folder shows its first image and the arrow keys step through it in a ring',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync('bedabelizer-folder-');
      final folder = Directory('${root.path}/shots')..createSync();
      // Natural order is a1, a2, a10. The widths tell the images apart on screen.
      File('${folder.path}/a10.png')
          .writeAsBytesSync(_png(4, 2, [10, 10, 200]));
      File('${folder.path}/a1.png').writeAsBytesSync(_png(2, 2, [200, 10, 10]));
      File('${folder.path}/a2.png').writeAsBytesSync(_png(3, 2, [10, 200, 10]));
      File('${folder.path}/notes.txt').writeAsStringSync('not an image');
      final empty = Directory('${root.path}/empty')..createSync();

      tester.view.physicalSize = const Size(1100, 720);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
      await tester.pumpWidget(
        BeDabelizerApp(engine: FfiEngine(background: false)),
      );
      await _until(tester, find.text('Add an operation to start.'));

      // Arrow keys do nothing before a folder is open.
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await tester.pump();
      expect(find.byKey(const Key('preview-title')), findsNothing);

      await dragFiles(tester, [folder.path]);
      await _until(tester, find.textContaining('2×2 from 2×2'));
      expect(
        _title(tester),
        contains('a1.png (1/3)'),
        reason: 'the first image of the folder is shown',
      );

      Future<void> press(LogicalKeyboardKey key, String expected) async {
        await tester.sendKeyEvent(key);
        await _until(
          tester,
          find.byWidgetPredicate(
            (w) => w is Text && (w.data ?? '').contains(expected),
          ),
        );
        expect(_title(tester), contains(expected));
      }

      await press(LogicalKeyboardKey.arrowRight, 'a2.png (2/3)');
      await press(LogicalKeyboardKey.arrowRight, 'a10.png (3/3)');
      await press(
        LogicalKeyboardKey.arrowRight,
        'a1.png (1/3)',
      ); // after the last comes the first
      await press(
        LogicalKeyboardKey.arrowLeft,
        'a10.png (3/3)',
      ); // before the first comes the last
      await press(LogicalKeyboardKey.arrowLeft, 'a2.png (2/3)');
      expect(
        find.textContaining('3×2 from 3×2'),
        findsOneWidget,
        reason: 'the picture changed too',
      );

      // A text field that has the cursor keeps its arrow keys.
      await tester.tap(find.widgetWithText(TextField, 'Output path'));
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await tester.pump(const Duration(milliseconds: 300));
      expect(_title(tester), contains('a2.png (2/3)'));

      // Clicking the picture gives the keys back to the window.
      await tester.tap(find.byKey(const Key('preview-pane')));
      await tester.pump();
      await press(LogicalKeyboardKey.arrowRight, 'a10.png (3/3)');

      // Opening an image by hand outside the folder ends the browsing.
      final stray = File('${root.path}/stray.png')
        ..writeAsBytesSync(_png(5, 2, [90, 90, 90]));
      await tester.enterText(
        find.widgetWithText(TextField, 'Image path'),
        stray.path,
      );
      await _until(tester, find.textContaining('5×2 from 5×2'));
      expect(_title(tester), isNot(contains('/3')));
      await tester.tap(find.byKey(const Key('preview-pane')));
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await tester.pump(const Duration(milliseconds: 300));
      expect(
        find.textContaining('5×2 from 5×2'),
        findsOneWidget,
        reason: 'no folder, so arrows do nothing',
      );

      // The Input folder button opens a folder the same way.
      FileSelectorPlatform.instance = _Files(folder.path);
      await tester.tap(find.text('Input folder'));
      await _until(
        tester,
        find.byWidgetPredicate(
          (w) => w is Text && (w.data ?? '').contains('a1.png (1/3)'),
        ),
      );

      // A folder with no images says so and keeps the current picture.
      await dragFiles(tester, [empty.path]);
      await _until(tester, find.textContaining('There are no images in'));

      root.deleteSync(recursive: true);
    },
  );

  testWidgets(
    'dropping several images browses them, and Run processes only those beside their originals',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync('bedabelizer-many-');
      final shots = Directory('${root.path}/shots')..createSync();
      final first = File('${shots.path}/b.png')
        ..writeAsBytesSync(_png(2, 2, [200, 10, 10]));
      final second = File('${shots.path}/a.png')
        ..writeAsBytesSync(_png(3, 2, [10, 200, 10]));
      final untouched = File('${shots.path}/c.png')
        ..writeAsBytesSync(_png(4, 2, [10, 10, 200]));

      tester.view.physicalSize = const Size(1100, 720);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
      await tester.pumpWidget(
        BeDabelizerApp(engine: FfiEngine(background: false)),
      );
      await _until(tester, find.text('Add an operation to start.'));

      // A stack whose results get their own names, so they can sit beside the originals.
      await _add(tester, 'name');
      await tester.tap(find.text('Set name').last);
      await _until(tester, find.byTooltip('Options'));
      await tester.tap(find.byTooltip('Options'));
      await _until(tester, find.text('Apply'));
      await tester.enterText(
        find.widgetWithText(TextFormField, 'Suffix'),
        '-done',
      );
      await tester.tap(find.text('Apply'));
      await _until(tester, find.textContaining('-done'));
      await _add(tester, 'save');
      await tester.tap(find.text('Save').last);
      await _until(tester, find.text('Save'));

      // Drop two of the three. They are browsed in the order dropped.
      await dragFiles(tester, [first.path, second.path]);
      await _until(
        tester,
        find.byWidgetPredicate(
          (w) => w is Text && (w.data ?? '').contains('b.png (1/2)'),
        ),
      );
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await _until(
        tester,
        find.byWidgetPredicate(
          (w) => w is Text && (w.data ?? '').contains('a.png (2/2)'),
        ),
      );
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await _until(
        tester,
        find.byWidgetPredicate(
          (w) => w is Text && (w.data ?? '').contains('b.png (1/2)'),
        ),
      );

      // The input path shows where they came from, and the window says where results go.
      expect(find.widgetWithText(TextField, shots.path), findsOneWidget);
      expect(find.byKey(const Key('picked-images')), findsOneWidget);
      expect(find.textContaining('2 dropped images'), findsOneWidget);
      expect(find.byKey(const Key('beside-hint')), findsOneWidget);
      expect(
        tester
            .widget<FilledButton>(find.byKey(const Key('run-batch')))
            .onPressed,
        isNotNull,
        reason: 'no output folder is needed for dropped images',
      );

      await tester.tap(find.byKey(const Key('run-batch')));
      await _until(tester, find.byKey(const Key('run-confirm')));
      await tester.tap(find.byKey(const Key('run-confirm')));
      await _until(tester, find.text('Batch report'));
      expect(File('${shots.path}/b-done.png').existsSync(), isTrue);
      expect(File('${shots.path}/a-done.png').existsSync(), isTrue);
      expect(
        File('${shots.path}/c-done.png').existsSync(),
        isFalse,
        reason: 'the image that was not dropped is left alone',
      );
      expect(
        untouched.existsSync() && first.existsSync() && second.existsSync(),
        isTrue,
        reason: 'originals stay',
      );
      await tester.tap(find.text('Close'));
      await tester.pump();

      // With an output folder set, the same images go there instead.
      final out = Directory('${root.path}/out');
      await tester.enterText(
        find.widgetWithText(TextField, 'Output path'),
        out.path,
      );
      await tester.pump();
      expect(find.byKey(const Key('beside-hint')), findsNothing);
      await tester.tap(find.byKey(const Key('run-batch')));
      await _until(tester, find.byKey(const Key('run-confirm')));
      await tester.tap(find.byKey(const Key('run-confirm')));
      await _until(tester, find.text('Batch report'));
      expect(File('${out.path}/b-done.png').existsSync(), isTrue);
      expect(File('${out.path}/c-done.png').existsSync(), isFalse);
      await tester.tap(find.text('Close'));
      await tester.pump();

      // Clearing the dropped set goes back to running the input folder, which needs an output.
      await tester.tap(find.byTooltip('Run the input folder instead'));
      await tester.pump();
      expect(find.byKey(const Key('picked-images')), findsNothing);
      await tester.enterText(find.widgetWithText(TextField, 'Output path'), '');
      await tester.pump();
      expect(find.text('Choose an output folder.'), findsOneWidget);

      root.deleteSync(recursive: true);
    },
  );

  testWidgets(
    'a file dropped on the Input path field makes its folder the input',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync(
        'bedabelizer-input-drop-',
      );
      final shots = Directory('${root.path}/shots')..createSync();
      File('${shots.path}/a1.png').writeAsBytesSync(_png(2, 2, [200, 10, 10]));
      final picked = File('${shots.path}/a2.png')
        ..writeAsBytesSync(_png(3, 2, [10, 200, 10]));
      File('${shots.path}/a3.png').writeAsBytesSync(_png(4, 2, [10, 10, 200]));
      final other = Directory('${root.path}/other')..createSync();
      File('${other.path}/z.png').writeAsBytesSync(_png(5, 2, [90, 90, 90]));

      tester.view.physicalSize = const Size(1100, 720);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
      await tester.pumpWidget(
        BeDabelizerApp(engine: FfiEngine(background: false)),
      );
      await _until(tester, find.text('Add an operation to start.'));
      final field = tester.getCenter(
        find.widgetWithText(TextField, 'Input path'),
      );

      // Hovering over the field says what a drop there will do.
      await dragFiles(tester, [picked.path], at: field, release: false);
      expect(
        find.text("Drop to use this file's folder as the input"),
        findsOneWidget,
      );
      await dragFiles(tester, [picked.path], enter: false);

      // The file's folder is now the input, and that file is the one on show.
      await _until(tester, find.widgetWithText(TextField, shots.path));
      await _until(
        tester,
        find.byWidgetPredicate(
          (w) => w is Text && (w.data ?? '').contains('a2.png (2/3)'),
        ),
      );
      expect(
        find.byKey(const Key('picked-images')),
        findsNothing,
        reason: 'the whole folder, not a dropped set',
      );
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await _until(
        tester,
        find.byWidgetPredicate(
          (w) => w is Text && (w.data ?? '').contains('a3.png (3/3)'),
        ),
      );

      // A folder dropped on the field becomes the input as it is.
      await dragFiles(tester, [other.path], at: field);
      await _until(tester, find.widgetWithText(TextField, other.path));
      await _until(
        tester,
        find.byWidgetPredicate(
          (w) => w is Text && (w.data ?? '').contains('z.png (1/1)'),
        ),
      );

      // The same file dropped on the preview instead just previews that one image.
      await dragFiles(tester, [picked.path]);
      await _until(tester, find.textContaining('3×2 from 3×2'));
      expect(
        find.widgetWithText(TextField, other.path),
        findsOneWidget,
        reason: 'the input folder is unchanged',
      );

      root.deleteSync(recursive: true);
    },
  );

  testWidgets('a long image path is shown whole, left aligned and wrapped', (
    tester,
  ) async {
    final engine = FfiEngine(background: false);
    await engine.call({'op': 'new'});
    await engine.call({'op': 'close_image'});
    final root = Directory.systemTemp.createTempSync('bedabelizer-longpath-');
    final deep = Directory(
      '${root.path}/${List.filled(6, 'a_rather_long_folder_name').join('/')}',
    )..createSync(recursive: true);
    final image = File('${deep.path}/mage_idle_s444_00001_.png')
      ..writeAsBytesSync(_png(4, 2, [9, 9, 9]));

    tester.view.physicalSize = const Size(1100, 720);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      BeDabelizerApp(engine: FfiEngine(background: false)),
    );
    await _until(tester, find.text('Add an operation to start.'));
    await dragFiles(tester, [image.path]);
    await _until(tester, find.textContaining('4×2 from 4×2'));

    final field = find.widgetWithText(TextField, image.path);
    expect(field, findsOneWidget);
    final pane = tester.getRect(find.byKey(const Key('preview-pane')));
    final box = tester.getRect(field);
    expect(
      box.left - pane.left,
      lessThan(20),
      reason: 'left aligned in the pane',
    );
    expect(
      box.width,
      greaterThan(pane.width - 40),
      reason: 'uses the pane width',
    );
    final text = tester.widget<TextField>(field);
    expect(
      text.maxLines,
      greaterThan(1),
      reason: 'a long path wraps instead of being cut',
    );
    final editable = tester.getRect(
      find.descendant(of: field, matching: find.byType(EditableText)),
    );
    expect(
      editable.height,
      greaterThan(24),
      reason: 'this path needs more than one line',
    );

    // The batch bar's folder paths are wide and wrap the same way, and line up.
    final input = find.widgetWithText(TextField, 'Input path');
    final output = find.widgetWithText(TextField, 'Output path');
    await tester.enterText(input, deep.path);
    await tester.enterText(output, '${deep.path}/results');
    await tester.pump();
    final inBox = tester.getRect(
      find.widgetWithText(TextField, deep.path).last,
    );
    final outBox = tester.getRect(
      find.widgetWithText(TextField, '${deep.path}/results'),
    );
    expect(
      inBox.left,
      outBox.left,
      reason: 'the two paths start at the same place',
    );
    expect(
      inBox.width,
      greaterThan(600),
      reason: 'the bar gives the path its width',
    );
    expect(
      tester
          .widget<TextField>(
            find.widgetWithText(TextField, '${deep.path}/results'),
          )
          .maxLines,
      greaterThan(1),
    );

    // A line break pasted into the field is dropped.
    await tester.enterText(field, 'a\nb');
    await tester.pump();
    expect(find.widgetWithText(TextField, 'ab'), findsOneWidget);

    root.deleteSync(recursive: true);
  });
}

/// Acts as the operating system dragging files over the window and letting go. The
/// `desktop_drop` plugin reports a drag with these channel calls.
Future<void> dragFiles(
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

/// What the pasteboard plugin's `image` call returns: the picture's bytes, or on Windows the
/// path of a file that holds them, which the package reads and deletes.
Object? _clipboardImage(Directory root, Uint8List? bytes) {
  if (bytes == null || !Platform.isWindows) {
    return bytes;
  }
  final file = File(
    '${root.path}${Platform.pathSeparator}clipboard-${DateTime.now().microsecondsSinceEpoch}.png',
  )..writeAsBytesSync(bytes);
  return file.path;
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
  Future<String?> getDirectoryPath({
    String? initialDirectory,
    String? confirmButtonText,
  }) async => path;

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
