import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/main.dart';
import 'package:bedabelizer/video_bar.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'qol_png.dart';

/// A stack with Restore / upscale (AI) is "slow" like the mask models: scrubbing shows the
/// raw frame only, and the model starts once, after the release has settled.
void main() {
  late Directory root;
  late File clip;

  setUp(() {
    root = Directory.systemTemp.createTempSync('bedabelizer-restore-scrub-');
    clip = File('${root.path}/clip.mp4')..writeAsBytesSync([0]);
  });
  tearDown(() => root.deleteSync(recursive: true));

  Future<_Engine> open(WidgetTester tester, {bool note = false}) async {
    final engine = _Engine(note: note);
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

  Slider slider(WidgetTester tester) =>
      tester.widget<Slider>(find.byKey(const Key('frame-slider')));

  testWidgets('dragging shows raw frames and the model does not start', (
    tester,
  ) async {
    final engine = await open(tester);
    final bar = slider(tester);
    bar.onChanged!(10);
    await tester.pump();
    bar.onChanged!(20);
    await tester.pump(const Duration(seconds: 2));
    expect(
      engine.count('video_frame'),
      0,
      reason: 'no model run while dragging',
    );
    expect(engine.peeked.last, 20);
  });

  testWidgets('release waits for the settle time, then runs the model once', (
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
    expect(engine.frames, [40]);
    engine.finishRun();
    await tester.pump();
    await tester.pump(const Duration(seconds: 2));
    expect(engine.count('video_frame'), 1, reason: 'one run, not one per step');
  });

  testWidgets(
    'a new scrub during the run shows the raw frame and drops the result',
    (tester) async {
      final engine = await open(tester);
      final bar = slider(tester);
      bar.onChanged!(5);
      bar.onChangeEnd!(5);
      await tester.pump(videoSettleTime + const Duration(milliseconds: 10));
      expect(engine.frames, [5]);
      bar.onChanged!(60);
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 10));
      engine.finishRun();
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 10));
      expect(find.text('Frame 61 of 100'), findsOneWidget);
      final image = tester.widget<Image>(
        find
            .descendant(
              of: find.byKey(const Key('preview-pane')),
              matching: find.byType(Image),
            )
            .first,
      );
      expect((image.image as MemoryImage).bytes, engine.rawPng);
    },
  );

  testWidgets(
    'the plain-resize note shows for a proxy and the line has its own icon',
    (tester) async {
      final engine = await open(tester, note: true);
      slider(tester).onChangeEnd!(7);
      await tester.pump(videoSettleTime + const Duration(milliseconds: 10));
      engine.finishRun();
      await tester.pump();
      await tester.pump();
      expect(find.byKey(const Key('restore-note')), findsOneWidget);
      expect(find.byIcon(Icons.auto_fix_high), findsWidgets);
      // The full render that follows a proxy runs its timer to the end.
      await tester.pump(const Duration(seconds: 3));
    },
  );
}

class _Engine implements Engine {
  _Engine({this.note = false});

  /// The settled result says it is a proxy with the plain-resize note.
  final bool note;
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
      'proxy': note && !raw,
      'restore_note': note && !raw
          ? 'Preview shows a plain resize; the AI result appears when edits settle'
          : null,
    },
    'video': {'path': 'clip', 'frame': frame, 'frames': 100},
    'state': _state(),
    'rev': 1,
    'raw': raw,
  };

  Map<String, dynamic> _state() => {
    'lines': [
      {
        'id': 'l1',
        'fn': 'restore_upscale',
        'enabled': true,
        'params': <String, dynamic>{},
      },
    ],
    'selection': 0,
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
          'id': 'restore_upscale',
          'name': 'Restore / upscale (AI)',
          'category': 'Filters',
          'backend': 'onnx_restore',
          'params': [],
        },
      ],
      'state': _state(),
      'rev': 1,
    };
  }
}
