import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/settings_panel.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

class _Failing implements Engine {
  @override
  Future<Map<String, dynamic>> call(Map<String, dynamic> request) async => {
    'ok': false,
    'message': 'no components here',
  };
}

void main() {
  testWidgets('Settings holds the agent switch and follows its state', (
    tester,
  ) async {
    final state = ValueNotifier<({bool on, String? socket})>((
      on: false,
      socket: null,
    ));
    final calls = <bool>[];
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: SettingsDialog(
            engine: _Failing(),
            agentControl: state,
            onAgentControl: (on) async {
              calls.add(on);
              state.value = (on: on, socket: on ? '/tmp/s.sock' : null);
            },
          ),
        ),
      ),
    );
    await tester.pump();
    await tester.pump();
    expect(find.text('Allow agents to control this app'), findsOneWidget);
    await tester.tap(find.byKey(const Key('agent-control')));
    await tester.pump();
    expect(calls, [true]);
    expect(find.textContaining('/tmp/s.sock'), findsOneWidget);
    expect(
      tester
          .widget<SwitchListTile>(find.byKey(const Key('agent-control')))
          .value,
      isTrue,
    );
  });

  testWidgets('without a window behind it, Settings has no agent switch', (
    tester,
  ) async {
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(body: SettingsDialog(engine: _Failing())),
      ),
    );
    await tester.pump();
    expect(find.byKey(const Key('agent-control')), findsNothing);
  });
}
