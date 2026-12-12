import 'dart:async';

import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/main.dart';
import 'package:bedabelizer/model_status.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// Real engine, except that Undo waits for [release] and `model_status` answers [model].
class _Held implements Engine {
  _Held(this.model);

  final Map<String, dynamic>? model;
  final release = Completer<void>();
  final _real = FfiEngine(background: false);

  @override
  Future<Map<String, dynamic>> call(Map<String, dynamic> request) async {
    if (request['op'] == 'model_status') {
      return {'ok': true, 'model': model};
    }
    if (request['op'] == 'undo') {
      await release.future;
    }
    return _real.call(request);
  }
}

void main() {
  test('the line joins the stage text and the elapsed time', () {
    expect(modelStatusLine(null), isNull);
    expect(modelStatusLine(<String, dynamic>{'text': ''}), isNull);
    expect(
      modelStatusLine(<String, dynamic>{
        'text': 'Running the model',
        'elapsed_secs': 12,
      }),
      '12 s · Running the model',
    );
    expect(
      modelStatusLine(<String, dynamic>{'text': 'Loading ONNX Runtime'}),
      'Loading ONNX Runtime',
    );
  });

  test('elapsed time reads in seconds, then minutes', () {
    expect(elapsedText(0), '0 s');
    expect(elapsedText(59), '59 s');
    expect(elapsedText(60), '1 min 00 s');
    expect(elapsedText(125), '2 min 05 s');
  });

  testWidgets('a busy window shows the stage the engine reports', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1100, 720);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final engine = _Held({
      'stage': 'compiling',
      'text': 'Compiling the model for Core ML (224 MB)',
      'elapsed_secs': 75,
    });
    await tester.pumpWidget(BeDabelizerApp(engine: engine));
    await tester.pump(const Duration(milliseconds: 200));
    expect(find.byKey(const Key('model-status')), findsNothing);

    await tester.tap(find.byTooltip('Undo'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 600));
    await tester.pump();
    expect(
      find.text('1 min 15 s · Compiling the model for Core ML (224 MB)'),
      findsOneWidget,
    );

    engine.release.complete();
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 600));
    expect(find.byKey(const Key('model-status')), findsNothing);
  });
}
