import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/settings_panel.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// Answers the components calls the way the engine does, without downloading anything.
class _Ben3Components implements Engine {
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
      {
        ..._component(
          'ben3',
          'BEN3',
          431727379,
          license: 'MIT + DINOv3',
        ),
        'license_text': 'BEN3 notice\n\nDINOv3 License (Meta): no military use, no reverse engineering.',
      },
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

Future<void> _open(WidgetTester tester) async {
  tester.view.physicalSize = const Size(1200, 900);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.resetPhysicalSize);
  addTearDown(tester.view.resetDevicePixelRatio);
  await tester.pumpWidget(
    MaterialApp(
      home: Scaffold(body: SettingsDialog(engine: _Ben3Components())),
    ),
  );
  await tester.pump();
  await tester.pump();
}

void main() {
  testWidgets('BEN3 is listed and its download shows the DINOv3 terms', (
    tester,
  ) async {
    await _open(tester);
    expect(find.byKey(const Key('component-ben3')), findsOneWidget);
    expect(find.text('Download 432 MB'), findsOneWidget);
    await tester.ensureVisible(find.byKey(const Key('download-ben3')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('download-ben3')));
    await tester.pumpAndSettle();
    expect(find.byKey(const Key('license-text')), findsOneWidget);
    expect(find.textContaining('no military use'), findsOneWidget);
    expect(find.byKey(const Key('accept-license')), findsOneWidget);
  });
}
