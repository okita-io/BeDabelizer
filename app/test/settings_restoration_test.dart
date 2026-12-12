import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/settings_panel.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// Answers the components calls the way the engine does, without downloading anything.
class _Components implements Engine {
  final calls = <Map<String, dynamic>>[];
  final installed = <String>{'onnxruntime', 'realcugan_2x'};
  final accepted = <String>{'onnxruntime', 'realcugan_2x'};
  bool coreml = false;
  bool checked = false;
  bool offerUpdates = false;
  String? checkError;

  Map<String, dynamic> _component(
    String id,
    String name,
    int bytes, {
    String group = 'Background removal',
    String license = 'MIT',
    String version = '1',
  }) => {
    'id': id,
    'name': name,
    'group': group,
    'description': '$name description.',
    'license': license,
    'license_text': '$license text for $name',
    'download_bytes': bytes,
    'disk_bytes': bytes,
    'installed': installed.contains(id),
    'accepted': accepted.contains(id),
    'unavailable': null,
    'progress': null,
    'version': version,
    'update': checked && offerUpdates && installed.contains(id)
        ? {
            'version': id == 'onnxruntime' ? '1.32.0' : '1234567',
            'bytes': bytes,
          }
        : null,
  };

  Map<String, dynamic> _status() => {
    'ok': true,
    'folder': '/tmp/components',
    'components': [
      _component('onnxruntime', 'ONNX Runtime 1.31.1', 12963208),
      _component(
        'realcugan_2x',
        'Real-CUGAN 2x',
        5167295,
        group: 'Image restoration',
      ),
      _component(
        'realesrgan_x4',
        'Real-ESRGAN x4plus',
        67051616,
        group: 'Image restoration',
        license: 'BSD-3-Clause',
      ),
    ],
    'planned': const [],
    'coreml': coreml,
    'coreml_supported': true,
    'memory_bytes': 25769803776,
    'available_memory_bytes': 8589934592,
    'restoration': {
      'usable_bytes': 6012954214,
      'limits': [
        {'scale': 2, 'tile': 512, 'max_megapixels': 120},
        {'scale': 4, 'tile': 256, 'max_megapixels': 60},
      ],
    },
    'check': {
      'running': false,
      'done': checked,
      'error': checkError,
      'source': 'x',
    },
  };

  @override
  Future<Map<String, dynamic>> call(Map<String, dynamic> request) async {
    calls.add(request);
    final id = request['id'] as String?;
    switch (request['op']) {
      case 'components_check':
        checked = true;
      case 'component_install':
        accepted.add(id!);
        installed.add(id);
      case 'components_settings':
        coreml = request['coreml'] == true;
    }
    return _status();
  }

  int count(String op) => calls.where((c) => c['op'] == op).length;
}

Future<_Components> _open(WidgetTester tester) async {
  final engine = _Components();
  tester.view.physicalSize = const Size(1200, 1400);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.resetPhysicalSize);
  addTearDown(tester.view.resetDevicePixelRatio);
  await tester.pumpWidget(
    MaterialApp(
      home: Scaffold(body: SettingsDialog(engine: engine)),
    ),
  );
  await tester.pump();
  await tester.pump();
  return engine;
}

void main() {
  testWidgets(
    'the restoration group lists its models and explains the memory limit',
    (tester) async {
      await _open(tester);
      expect(find.text('Image restoration'), findsOneWidget);
      expect(find.byKey(const Key('component-realcugan_2x')), findsOneWidget);
      expect(find.byKey(const Key('component-realesrgan_x4')), findsOneWidget);
      final intro = tester.widget<Text>(
        find.byKey(const Key('restoration-intro')),
      );
      final text = intro.data!;
      expect(text, contains('no fixed megapixel cap'));
      expect(text, contains('8.0 GB of memory is free'));
      expect(text, contains('120 MP at 2x and 60 MP at 4x'));
      expect(text, contains('never uses a model with restricted licence'));
    },
  );

  testWidgets(
    'a restoration model downloads only after its licence is accepted',
    (tester) async {
      final engine = await _open(tester);
      await tester.ensureVisible(
        find.byKey(const Key('download-realesrgan_x4')),
      );
      await tester.pumpAndSettle();
      expect(find.text('Download 67 MB'), findsOneWidget);
      await tester.tap(find.byKey(const Key('download-realesrgan_x4')));
      await tester.pumpAndSettle();
      expect(
        find.textContaining('BSD-3-Clause text for Real-ESRGAN'),
        findsOneWidget,
      );
      expect(
        engine.count('component_install'),
        0,
        reason: 'nothing before Accept',
      );
      await tester.tap(find.byKey(const Key('accept-license')));
      await tester.pumpAndSettle();
      expect(engine.count('component_install'), 1);
    },
  );

  testWidgets(
    'Check for models only looks up; Update shows the new version and needs a click',
    (tester) async {
      final engine = await _open(tester);
      expect(find.byKey(const Key('check-models')), findsOneWidget);
      expect(
        engine.count('components_check'),
        0,
        reason: 'no lookup until pressed',
      );
      expect(find.textContaining('Update ->'), findsNothing);

      engine.offerUpdates = true;
      await tester.ensureVisible(find.byKey(const Key('check-models')));
      await tester.tap(find.byKey(const Key('check-models')));
      await tester.pumpAndSettle();
      expect(engine.count('components_check'), 1);
      expect(find.text('Update -> v1234567'), findsOneWidget);
      expect(find.byKey(const Key('update-onnxruntime')), findsOneWidget);
      expect(find.text('Update -> 1.32'), findsOneWidget);
      expect(
        find.text(
          '2 updates found. Nothing is downloaded until you press Update.',
        ),
        findsOneWidget,
      );
      expect(
        engine.count('component_update'),
        0,
        reason: 'never without a click',
      );
      expect(engine.count('component_install'), 0);

      await tester.ensureVisible(find.byKey(const Key('update-realcugan_2x')));
      await tester.tap(find.byKey(const Key('update-realcugan_2x')));
      await tester.pumpAndSettle();
      expect(engine.count('component_update'), 1);
      expect(engine.calls.last['id'], 'realcugan_2x');
    },
  );

  testWidgets('a failed lookup is shown and nothing is offered', (
    tester,
  ) async {
    final engine = await _open(tester);
    engine.checkError = 'could not look up the latest models: offline';
    await tester.ensureVisible(find.byKey(const Key('check-models')));
    await tester.tap(find.byKey(const Key('check-models')));
    await tester.pumpAndSettle();
    expect(find.textContaining('offline'), findsOneWidget);
    expect(find.textContaining('Update ->'), findsNothing);
  });

  testWidgets('Core ML is off until the user turns it on', (tester) async {
    final engine = await _open(tester);
    final tile = tester.widget<SwitchListTile>(find.byKey(const Key('coreml')));
    expect(tile.value, isFalse);
    await tester.ensureVisible(find.byKey(const Key('coreml')));
    await tester.tap(find.byKey(const Key('coreml')));
    await tester.pumpAndSettle();
    expect(engine.coreml, isTrue);
  });
}
