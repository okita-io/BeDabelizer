import 'dart:io';

import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/eyedropper.dart';
import 'package:bedabelizer/main.dart';
import 'package:file_selector_platform_interface/file_selector_platform_interface.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// End-to-end smoke test: a real video opened in the window, stepped with the
/// arrow keys, then saved through the stack.
void main() {
  late Directory root;
  late File clip;

  setUpAll(() async {
    final ffmpeg = await Process.run('ffmpeg', ['-version']);
    if (ffmpeg.exitCode != 0) {
      fail('ffmpeg is not installed, so the video smoke test cannot run');
    }
    root = Directory.systemTemp.createTempSync('bedabelizer-video-smoke-');
    clip = File('${root.path}/clip.mp4');
    final made = await Process.run('ffmpeg', [
      '-y',
      '-hide_banner',
      '-loglevel',
      'error',
      '-f',
      'lavfi',
      '-i',
      'testsrc=size=16x16:rate=10:duration=0.3',
      '-pix_fmt',
      'yuv420p',
      '-g',
      '1',
      clip.path,
    ]);
    if (made.exitCode != 0) {
      fail('could not make the test video: ${made.stderr}');
    }
  });

  tearDownAll(() {
    if (root.existsSync()) {
      root.deleteSync(recursive: true);
    }
  });

  testWidgets(
    'a video opens on frame 1, arrows step frames, and Save frame writes the stack',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      await _show(tester);

      await tester.enterText(
        find.widgetWithText(TextField, 'Image path'),
        clip.path,
      );
      await _until(tester, find.text('Frame 1 of 3'));
      expect(find.byKey(const Key('frame-slider')), findsOneWidget);
      expect(find.text('Save frame'), findsOneWidget);
      expect(_title(tester), contains('clip.mp4'));
      expect(_title(tester), contains('frame 1 of 3'));
      expect(
        find.widgetWithText(TextField, clip.path),
        findsOneWidget,
        reason: 'the path field keeps the video, not the extracted frame',
      );

      await tester.tap(find.byKey(const Key('preview-pane')));
      await tester.pump();
      await _step(tester, LogicalKeyboardKey.arrowRight, 'Frame 2 of 3');
      await _step(tester, LogicalKeyboardKey.arrowRight, 'Frame 3 of 3');
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await tester.pump(const Duration(milliseconds: 400));
      expect(
        find.text('Frame 3 of 3'),
        findsWidgets,
        reason: 'the last frame does not wrap',
      );
      await _step(tester, LogicalKeyboardKey.arrowLeft, 'Frame 2 of 3');
      await _step(tester, LogicalKeyboardKey.arrowLeft, 'Frame 1 of 3');

      final plain = File('${root.path}/plain.png');
      FileSelectorPlatform.instance = _SaveTo(plain.path);
      await tester.tap(find.byKey(const Key('save-image')));
      await _untilFile(tester, plain);

      await _add(tester, 'invert (color');
      await tester.tap(find.text('Invert (color only)').last);
      await _until(tester, find.textContaining('Invert (color only)'));

      final edited = File('${root.path}/edited.png');
      FileSelectorPlatform.instance = _SaveTo(edited.path);
      await tester.tap(find.byKey(const Key('save-image')));
      await _untilFile(tester, edited);
      await _until(tester, find.byKey(const Key('saved-image')));

      final before = decodePng(plain.readAsBytesSync())!;
      final after = decodePng(edited.readAsBytesSync())!;
      expect((before.width, before.height), (16, 16));
      expect((after.width, after.height), (16, 16));
      expect(
        after.rgba,
        isNot(equals(before.rgba)),
        reason: 'Save frame runs the stack, so invert changes the picture',
      );

      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
    },
  );

  testWidgets('dropping a video shows the frame counter', (tester) async {
    final engine = FfiEngine(background: false);
    await engine.call({'op': 'new'});
    await engine.call({'op': 'close_image'});
    await _show(tester);

    await _drop(tester, [clip.path]);
    await _until(tester, find.text('Frame 1 of 3'));
    expect(_title(tester), contains('clip.mp4'));
    expect(find.text('Save frame'), findsOneWidget);

    await engine.call({'op': 'new'});
    await engine.call({'op': 'close_image'});
  });
}

Future<void> _show(WidgetTester tester) async {
  tester.view.physicalSize = const Size(1100, 720);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.resetPhysicalSize);
  addTearDown(tester.view.resetDevicePixelRatio);
  await tester.pumpWidget(BeDabelizerApp(engine: FfiEngine(background: false)));
  await _until(tester, find.text('Add an operation to start.'));
}

Future<void> _step(
  WidgetTester tester,
  LogicalKeyboardKey key,
  String frame,
) async {
  await tester.sendKeyEvent(key);
  await _until(tester, find.text(frame));
  expect(_title(tester), contains(frame.replaceFirst('Frame ', 'frame ')));
}

Future<void> _add(WidgetTester tester, String query) async {
  await tester.tap(find.byKey(const Key('add-operation')));
  await _until(tester, find.byKey(const Key('catalog-search')));
  await tester.enterText(find.byKey(const Key('catalog-search')), query);
  await tester.pump();
}

Future<void> _drop(WidgetTester tester, List<String> paths) async {
  const codec = StandardMethodCodec();
  final messenger = tester.binding.defaultBinaryMessenger;
  Future<void> send(String method, Object? arguments) =>
      messenger.handlePlatformMessage(
        'desktop_drop',
        codec.encodeMethodCall(MethodCall(method, arguments)),
        (_) {},
      );
  await send('entered', [400.0, 300.0]);
  await tester.pump();
  await send('performOperation', paths);
  await tester.pump();
}

Future<void> _untilFile(WidgetTester tester, File file) async {
  final deadline = DateTime.now().add(const Duration(seconds: 20));
  while (DateTime.now().isBefore(deadline)) {
    await tester.pump(const Duration(milliseconds: 100));
    if (file.existsSync() && file.lengthSync() > 32) {
      return;
    }
  }
  fail('timed out waiting for ${file.path}');
}

Future<void> _until(WidgetTester tester, Finder finder) async {
  final deadline = DateTime.now().add(const Duration(seconds: 20));
  while (DateTime.now().isBefore(deadline)) {
    await tester.pump(const Duration(milliseconds: 100));
    if (finder.evaluate().isNotEmpty) {
      return;
    }
  }
  final texts = find.byType(Text).evaluate().map((element) {
    final widget = element.widget;
    return widget is Text ? widget.data : null;
  }).whereType<String>();
  fail('timed out waiting for $finder\nvisible text: ${texts.join(' | ')}');
}

String _title(WidgetTester tester) {
  final widget = tester.widget<Text>(find.byKey(const Key('preview-title')));
  return widget.data ?? '';
}

class _SaveTo extends FileSelectorPlatform {
  _SaveTo(this.path);

  final String path;

  @override
  Future<XFile?> openFile({
    List<XTypeGroup>? acceptedTypeGroups,
    String? initialDirectory,
    String? confirmButtonText,
  }) async => XFile(path);

  @override
  Future<String?> getDirectoryPath({
    String? initialDirectory,
    String? confirmButtonText,
  }) async => path;

  @override
  Future<FileSaveLocation?> getSaveLocation({
    List<XTypeGroup>? acceptedTypeGroups,
    SaveDialogOptions options = const SaveDialogOptions(),
  }) async => FileSaveLocation(path);
}
