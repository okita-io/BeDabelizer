import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/settings_panel.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// Answers the components calls the way the engine does, without downloading anything.
class _Components implements Engine {
  final calls = <Map<String, dynamic>>[];
  final installed = <String>{};
  final accepted = <String>{};
  String? running;
  bool coreml = false;
  bool gpu = false;
  bool gpuAvailable = true;

  Map<String, dynamic> _component(
    String id,
    String name,
    int bytes, {
    String? group,
    String license = 'MIT',
  }) => {
    'id': id,
    'name': name,
    'group': ?group,
    'description': '$name description.',
    'license': license,
    'license_text': 'MIT License\n\nPermission is hereby granted for $name.',
    'download_bytes': bytes,
    'disk_bytes': bytes,
    'installed': installed.contains(id),
    'accepted': accepted.contains(id),
    'unavailable': null,
    'progress': running == id
        ? {'running': true, 'done': bytes ~/ 2, 'total': bytes, 'error': null}
        : null,
  };

  Map<String, dynamic> _status() => {
    'ok': true,
    'folder': '/tmp/components',
    'components': [
      _component('onnxruntime', 'ONNX Runtime 1.31.1', 12963208),
      _component('birefnet_lite', 'BiRefNet Lite', 224005088),
      _component('birefnet', 'BiRefNet', 972666916),
      _component(
        'ffmpeg',
        'ffmpeg 7.1.1',
        20000000,
        group: 'Video',
        license: 'LGPL-2.1-or-later',
      ),
    ],
    'planned': [
      {
        'id': 'imagemagick',
        'name': 'ImageMagick',
        'license': 'ImageMagick',
        'reason': 'Not built yet.',
      },
    ],
    'coreml': coreml,
    'coreml_supported': true,
    'gpu': {
      'enabled': gpu,
      'available': gpuAvailable,
      'adapter': gpuAvailable ? 'Apple M4' : null,
      'backend': gpuAvailable ? 'Metal' : null,
      'reason': gpuAvailable ? null : 'no usable GPU',
      'operations': [
        {'id': 'blur_gauss', 'name': 'Blur (Gaussian)'},
        {'id': 'glow', 'name': 'Glow'},
      ],
    },
    'memory_bytes': 25769803776,
  };

  @override
  Future<Map<String, dynamic>> call(Map<String, dynamic> request) async {
    calls.add(request);
    final id = request['id'] as String?;
    switch (request['op']) {
      case 'component_install':
        if (request['accept_license'] != true && !accepted.contains(id)) {
          return {'ok': false, 'message': 'accept the license'};
        }
        accepted.add(id!);
        running = id;
      case 'component_cancel':
        running = null;
      case 'component_remove':
        installed.remove(id);
      case 'components_settings':
        if (request.containsKey('coreml')) {
          coreml = request['coreml'] == true;
        }
        if (request.containsKey('gpu')) {
          gpu = request['gpu'] == true;
        }
    }
    return _status();
  }
}

Future<_Components> _open(WidgetTester tester) async {
  final engine = _Components();
  tester.view.physicalSize = const Size(1200, 900);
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
    'a download asks for its license first, and cancel downloads nothing',
    (tester) async {
      final engine = await _open(tester);
      expect(find.byKey(const Key('component-birefnet_lite')), findsOneWidget);
      expect(find.text('Download 224 MB'), findsOneWidget);
      expect(find.text('Download 973 MB'), findsOneWidget);
      expect(find.byKey(const Key('download-ffmpeg')), findsOneWidget);
      expect(
        find.textContaining('ffmpeg is required to read a video file'),
        findsOneWidget,
      );
      expect(find.byKey(const Key('planned-imagemagick')), findsOneWidget);

      await tester.tap(find.byKey(const Key('download-birefnet_lite')));
      await tester.pumpAndSettle();
      expect(find.byKey(const Key('license-text')), findsOneWidget);
      expect(
        find.textContaining('Permission is hereby granted for BiRefNet Lite'),
        findsOneWidget,
      );
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(
        engine.calls.where((c) => c['op'] == 'component_install'),
        isEmpty,
      );

      await tester.tap(find.byKey(const Key('download-birefnet_lite')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const Key('accept-license')));
      await tester.pump();
      await tester.pump();
      final install = engine.calls.lastWhere(
        (c) => c['op'] == 'component_install',
      );
      expect(install['id'], 'birefnet_lite');
      expect(install['accept_license'], isTrue);
      expect(find.byKey(const Key('progress-birefnet_lite')), findsOneWidget);
      expect(find.text('Close (downloads continue)'), findsOneWidget);

      // The panel polls while a download runs; finishing shows Remove.
      engine
        ..running = null
        ..installed.add('birefnet_lite');
      await tester.pump(const Duration(milliseconds: 500));
      await tester.pump();
      expect(find.byKey(const Key('remove-birefnet_lite')), findsOneWidget);
      expect(find.byKey(const Key('progress-birefnet_lite')), findsNothing);

      await tester.tap(find.byKey(const Key('remove-birefnet_lite')));
      await tester.pump();
      await tester.pump();
      expect(find.byKey(const Key('download-birefnet_lite')), findsOneWidget);
    },
  );

  testWidgets(
    'an accepted license is not asked again, and Core ML can be switched on',
    (tester) async {
      final engine = await _open(tester);
      engine.accepted.add('onnxruntime');
      await tester.ensureVisible(find.byKey(const Key('coreml')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('coreml')));
      await tester.pump();
      await tester.pump();
      expect(engine.coreml, isTrue);
      await tester.ensureVisible(find.byKey(const Key('download-onnxruntime')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('download-onnxruntime')));
      await tester.pump();
      await tester.pump();
      expect(find.byKey(const Key('license-text')), findsNothing);
      expect(engine.running, 'onnxruntime');
      await tester.ensureVisible(find.byKey(const Key('cancel-onnxruntime')));
      await tester.pump();
      await tester.tap(find.byKey(const Key('cancel-onnxruntime')));
      await tester.pump();
      await tester.pump();
      expect(engine.running, isNull);
    },
  );

  testWidgets('Enable GPU switches the GPU on and lists what it speeds up', (
    tester,
  ) async {
    final engine = await _open(tester);
    expect(find.text('Enable GPU'), findsOneWidget);
    expect(find.textContaining('Apple M4 (Metal)'), findsOneWidget);
    expect(find.byKey(const Key('gpu-op-blur_gauss')), findsOneWidget);
    expect(find.byKey(const Key('gpu-op-glow')), findsOneWidget);
    await tester.tap(find.byKey(const Key('gpu')));
    await tester.pump();
    await tester.pump();
    expect(engine.gpu, isTrue);
    expect(
      tester.widget<SwitchListTile>(find.byKey(const Key('gpu'))).value,
      isTrue,
    );
    final call = engine.calls.lastWhere(
      (c) => c['op'] == 'components_settings',
    );
    expect(
      call.containsKey('coreml'),
      isFalse,
      reason: 'only the GPU choice changes',
    );
  });

  testWidgets('without a GPU the switch is off, disabled and says why', (
    tester,
  ) async {
    final engine = _Components()..gpuAvailable = false;
    tester.view.physicalSize = const Size(1200, 900);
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
    final tile = tester.widget<SwitchListTile>(find.byKey(const Key('gpu')));
    expect(tile.onChanged, isNull);
    expect(tile.value, isFalse);
    expect(find.textContaining('no usable GPU'), findsOneWidget);
  });
}
