import 'package:bedabelizer/video_bar.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  testWidgets('the frame bar counts frames and reports a chosen frame', (
    tester,
  ) async {
    var scrubbed = 0;
    var committed = 0;
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: VideoFrameBar(
            frame: 0,
            frames: 5,
            onScrub: (frame) => scrubbed = frame,
            onCommit: (frame) => committed = frame,
          ),
        ),
      ),
    );

    expect(find.text('Frame 1 of 5'), findsOneWidget);
    expect(find.byKey(const Key('frame-slider')), findsOneWidget);

    await tester.drag(
      find.byKey(const Key('frame-slider')),
      const Offset(200, 0),
    );
    await tester.pumpAndSettle();
    expect(scrubbed, greaterThan(0));
    expect(committed, scrubbed);
  });

  testWidgets('one frame has a counter and no slider', (tester) async {
    await tester.pumpWidget(
      const MaterialApp(
        home: Scaffold(
          body: VideoFrameBar(
            frame: 0,
            frames: 1,
            onScrub: _ignore,
            onCommit: _ignore,
          ),
        ),
      ),
    );
    expect(find.text('Frame 1 of 1'), findsOneWidget);
    expect(find.byKey(const Key('frame-slider')), findsNothing);
  });
}

void _ignore(int frame) {}
