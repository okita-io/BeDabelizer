import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/video_bar.dart';
import 'package:bedabelizer/main.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'qol_png.dart';

/// Scrubbing a video: the raw frame shows at once, the stack (here with an AI line) runs
/// only on the frame the user settles on, and a move during the run drops its result.
void main() {
  late Directory root;
  late File clip;

  setUp(() {
    root = Directory.systemTemp.createTempSync('bedabelizer-scrub-widget-');
    clip = File('${root.path}/clip.mp4')..writeAsBytesSync([0]);
  });
  tearDown(() => root.deleteSync(recursive: true));

  Future<_Engine> open(WidgetTester tester, {bool ai = true}) async {
    final engine = _Engine(ai: ai);
    tester.view.physicalSize = const Size(1100, 720);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(BeDabelizerApp(engine: engine));
    await tester.pumpAndSettle();
    await tester.enterText(
      find.widgetWithText(TextField, 'Image path'),
      clip.path,
    );
    await tester.pump();
    await tester.pump();
    expect(find.text('Frame 1 of 100'), findsOneWidget);
    engine.calls.clear();
    return engine;
  }

  List<int> shown(WidgetTester tester) {
    final image = tester.widget<Image>(
      find
          .descendant(
            of: find.byKey(const Key('preview-pane')),
            matching: find.byType(Image),
          )
          .first,
    );
    return (image.image as MemoryImage).bytes;
  }

  Slider slider(WidgetTester tester) =>
      tester.widget<Slider>(find.byKey(const Key('frame-slider')));

  testWidgets('dragging shows raw frames and runs no stack', (tester) async {
    final engine = await open(tester);
    final bar = slider(tester);
    bar.onChanged!(10);
    await tester.pump();
    bar.onChanged!(20);
    await tester.pump();
    bar.onChanged!(30);
    await tester.pump(const Duration(seconds: 2));

    expect(find.text('Frame 31 of 100'), findsOneWidget);
    expect(
      engine.count('video_frame'),
      0,
      reason: 'no stack run while dragging',
    );
    expect(engine.peeked.last, 30, reason: 'the raw frame follows the slider');
    expect(shown(tester), engine.rawPng);
  });

  testWidgets('release waits for the settle time, then runs the stack once', (
    tester,
  ) async {
    final engine = await open(tester);
    final bar = slider(tester);
    bar.onChanged!(40);
    await tester.pump();
    bar.onChangeEnd!(40);
    await tester.pump(videoSettleTime - const Duration(milliseconds: 50));
    expect(
      engine.count('video_frame'),
      0,
      reason: 'still inside the settle time',
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(engine.count('video_frame'), 1);
    expect(engine.frames.single, 40);
    engine.finishRun();
    await tester.pump();
    await tester.pump(const Duration(seconds: 2));
    expect(engine.count('video_frame'), 1, reason: 'one run, not one per step');
    expect(
      shown(tester),
      engine.resultPng,
      reason: 'the result replaced the raw frame',
    );
  });

  testWidgets('arrow keys show each frame at once and run the stack once', (
    tester,
  ) async {
    final engine = await open(tester);
    await tester.tap(find.byKey(const Key('preview-pane')));
    for (var i = 0; i < 3; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await tester.pump(const Duration(milliseconds: 50));
    }
    expect(find.text('Frame 4 of 100'), findsOneWidget);
    expect(engine.peeked, [1, 2, 3]);
    expect(engine.count('video_frame'), 0);
    await tester.pump(videoSettleTime);
    expect(engine.frames, [3]);
    engine.finishRun();
    await tester.pump();
  });

  testWidgets(
    'moving during the run drops its result and shows the new raw frame',
    (tester) async {
      final engine = await open(tester);
      final bar = slider(tester);
      bar.onChanged!(5);
      bar.onChangeEnd!(5);
      await tester.pump(videoSettleTime + const Duration(milliseconds: 10));
      expect(engine.frames, [5], reason: 'the run for frame 6 is in flight');

      bar.onChanged!(60);
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 10));
      expect(engine.peeked.last, 60);
      expect(shown(tester), engine.rawPng);

      // The stale run now ends with a result for frame 5. It must not be drawn.
      engine.finishRun();
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 10));
      expect(
        shown(tester),
        engine.rawPng,
        reason: 'the stale result was dropped',
      );
      expect(find.text('Frame 61 of 100'), findsOneWidget);
      expect(engine.count('video_frame'), 1);
    },
  );

  testWidgets('a stack without an AI line runs at once after the raw frame', (
    tester,
  ) async {
    final engine = await open(tester, ai: false);
    slider(tester).onChangeEnd!(7);
    await tester.pump(const Duration(milliseconds: 10));
    await tester.pump(const Duration(milliseconds: 10));
    expect(engine.frames, [7], reason: 'no settle wait for a cheap stack');
    engine.finishRun();
    await tester.pump();
  });
}

class _Engine implements Engine {
  _Engine({required this.ai});

  final bool ai;
  final calls = <Map<String, dynamic>>[];
  Completer<Map<String, dynamic>>? _run;
  int _runFrame = 0;
  final rawPng = qolPng(4, 4, [200, 0, 0]);
  final resultPng = qolPng(4, 4, [0, 200, 0]);

  int count(String op) => calls.where((c) => c['op'] == op).length;
  List<int> get peeked => [
    for (final c in calls)
      if (c['op'] == 'video_peek') c['frame'] as int,
  ];
  List<int> get frames => [
    for (final c in calls)
      if (c['op'] == 'video_frame') c['frame'] as int,
  ];

  /// Completes the run in flight, as the engine would when the model finishes.
  void finishRun() {
    _run?.complete(_preview(_runFrame, raw: false));
    _run = null;
  }

  Map<String, dynamic> _preview(int frame, {required bool raw}) => {
    'ok': true,
    'preview': {
      'png': base64Encode(raw ? rawPng : resultPng),
      'width': 4,
      'height': 4,
      'line_width': 4,
      'line_height': 4,
      'source_width': 4,
      'source_height': 4,
      'proxy': false,
    },
    'video': {'path': 'clip', 'frame': frame, 'frames': 100},
    'state': _state(),
    'rev': 1,
    'raw': raw,
  };

  Map<String, dynamic> _state() => {
    'lines': [
      if (ai)
        {
          'id': 'l1',
          'fn': 'select_subject',
          'enabled': true,
          'params': <String, dynamic>{},
        },
    ],
    'selection': ai ? 0 : null,
    'alerts': [],
    'image': null,
  };

  @override
  Future<Map<String, dynamic>> call(Map<String, dynamic> request) async {
    calls.add(Map<String, dynamic>.from(request));
    switch (request['op']) {
      case 'wait_change':
        return Completer<Map<String, dynamic>>().future;
      case 'video_peek':
        return _preview(request['frame'] as int, raw: true);
      case 'video_frame':
        final frame = request['frame'] as int;
        if (calls.where((c) => c['op'] == 'video_frame').length == 1 &&
            frame == 0) {
          // Opening the video: finished at once.
          return _preview(0, raw: false);
        }
        _runFrame = frame;
        final run = _run = Completer<Map<String, dynamic>>();
        final result = await run.future;
        // The window decides whether this result is drawn; record what was sent.
        return result;
    }
    return {
      'ok': true,
      'catalog': [
        {
          'id': 'select_subject',
          'name': 'Select subject (AI)',
          'category': 'Selection',
          'backend': 'onnx',
          'params': [],
        },
      ],
      'state': _state(),
      'rev': 1,
    };
  }
}
