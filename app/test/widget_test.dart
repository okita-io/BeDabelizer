import 'dart:async';

import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/main.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  testWidgets('shell shows the stack, preview, and batch bar', (tester) async {
    await tester.pumpWidget(BeDabelizerApp(engine: _FakeEngine()));
    await tester.pumpAndSettle();

    expect(find.text('BeDabelizer'), findsOneWidget);
    expect(find.byKey(const Key('stack-pane')), findsOneWidget);
    expect(find.byKey(const Key('preview-pane')), findsOneWidget);
    expect(find.text('Open an image to preview the selected line.'), findsOneWidget);
    expect(find.text('Add an operation to start.'), findsOneWidget);
    expect(tester.widget<FilledButton>(find.byKey(const Key('run-batch'))).onPressed, isNull);
    expect(find.text('Choose an input folder.'), findsOneWidget);
  });

  testWidgets('adding an operation inserts it under the selection', (tester) async {
    final engine = _FakeEngine();
    await tester.pumpWidget(BeDabelizerApp(engine: engine));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const Key('add-operation')));
    await tester.pumpAndSettle();
    await tester.enterText(find.byKey(const Key('catalog-search')), 'crop');
    await tester.pump();
    expect(find.text('Resize (percent)'), findsNothing);
    expect(find.text('Crop (pixels)'), findsOneWidget);

    await tester.tap(find.text('Crop (pixels)'));
    await tester.pumpAndSettle();

    expect(find.text('Crop (pixels)'), findsOneWidget);
    expect(engine.calls.any((call) => call['op'] == 'insert' && call['fn'] == 'crop_px'), isTrue);
  });

  testWidgets('alerts keep Run disabled and explain why', (tester) async {
    await tester.pumpWidget(BeDabelizerApp(engine: _FakeEngine(alert: true)));
    await tester.pumpAndSettle();

    expect(find.text('Fix the alerts before running.'), findsOneWidget);
    expect(tester.widget<FilledButton>(find.byKey(const Key('run-batch'))).onPressed, isNull);
  });

  testWidgets('with agent control on, the window follows edits made from outside', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    final engine = _FakeEngine();
    await tester.pumpWidget(BeDabelizerApp(engine: engine));
    await tester.pumpAndSettle();
    expect(find.text('Allow agents to control this app'), findsOneWidget);
    expect(engine.calls.any((call) => call['op'] == 'wait_change'), isFalse);

    await tester.tap(find.byKey(const Key('agent-control')));
    await tester.pumpAndSettle();
    expect(engine.calls.any((call) => call['op'] == 'control_start'), isTrue);
    expect(tester.widget<Switch>(find.byKey(const Key('agent-control'))).value, isTrue);
    expect(engine.calls.any((call) => call['op'] == 'wait_change'), isTrue);

    // Someone else edits the document. The window picks it up without any tap.
    expect(find.textContaining('flip_h'), findsNothing);
    engine.externalEdit();
    await tester.pumpAndSettle();
    // The line shows its operation name in more than one place, so any match will do.
    expect(find.textContaining('flip_h'), findsWidgets);

    await tester.tap(find.byKey(const Key('agent-control')));
    await tester.pumpAndSettle();
    expect(engine.calls.any((call) => call['op'] == 'control_stop'), isTrue);
    expect(tester.widget<Switch>(find.byKey(const Key('agent-control'))).value, isFalse);
  });
}

class _FakeEngine implements Engine {
  _FakeEngine({this.alert = false});

  final bool alert;
  final calls = <Map<String, dynamic>>[];
  final lines = <Map<String, dynamic>>[];
  Completer<Map<String, dynamic>>? _pendingWait;
  bool _control = false;
  int _rev = 1;

  /// An edit that did not come from the window, like an agent would make.
  void externalEdit() {
    _rev++;
    lines.add({'id': 'x$_rev', 'fn': 'flip_h', 'enabled': true, 'params': {}});
    _pendingWait?.complete({'ok': true, 'rev': _rev, 'changed': true});
    _pendingWait = null;
  }

  static final catalog = [
    {
      'id': 'resize_pct',
      'name': 'Resize (percent)',
      'category': 'Geometry',
      'params': [
        {'key': 'percent', 'label': 'Percent', 'kind': 'percent', 'default': 100},
      ],
    },
    {
      'id': 'crop_px',
      'name': 'Crop (pixels)',
      'category': 'Geometry',
      'params': [
        {'key': 'rect', 'label': 'Box', 'kind': 'rect', 'default': [0, 0, 100, 100]},
      ],
    },
    {
      'id': 'save',
      'name': 'Save',
      'category': 'Output',
      'params': [
        {'key': 'if_exists', 'label': 'If the file exists', 'kind': 'enum', 'choices': ['skip', 'overwrite'], 'default': 'skip'},
      ],
    },
  ];

  @override
  Future<Map<String, dynamic>> call(Map<String, dynamic> request) async {
    calls.add(Map<String, dynamic>.from(request));
    if (request['op'] == 'wait_change') {
      // Holds until externalEdit, like the real engine holds until something changes.
      _pendingWait = Completer<Map<String, dynamic>>();
      return _pendingWait!.future;
    }
    switch (request['op']) {
      case 'control_start':
        _control = true;
      case 'control_stop':
        _control = false;
      case 'insert':
        lines.add({
          'id': 'l${lines.length + 1}',
          'fn': request['fn'],
          'enabled': true,
          'params': {'rect': [0, 0, 1, 1]},
        });
      case 'remove':
        if (lines.isNotEmpty) {
          lines.removeLast();
        }
      case 'enable':
        final line = lines.cast<Map<String, dynamic>?>().firstWhere(
          (line) => line?['id'] == request['id'],
          orElse: () => null,
        );
        if (line != null) {
          line['enabled'] = request['enabled'];
        }
    }
    return {
      'ok': true,
      'catalog': catalog,
      'state': _state(),
      'rev': _rev,
      'control': {'running': _control, 'socket': _control ? '/tmp/a.sock' : null},
    };
  }

  Map<String, dynamic> _state() {
    return {
      'lines': lines,
      'selection': lines.isEmpty ? null : lines.length - 1,
      'alerts': alert
          ? [
              {'line_id': 'missing', 'code': 'E_UNKNOWN_FN', 'message': 'unknown operation'},
            ]
          : [],
      'image': null,
    };
  }
}
