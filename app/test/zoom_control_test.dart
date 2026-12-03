import 'dart:io';
import 'dart:typed_data';

import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/main.dart';
import 'package:bedabelizer/zoom_control.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  test('zooms are written and read back the way a person types them', () {
    expect(formatZoom(100), '100%');
    expect(formatZoom(33.33), '33%');
    expect(formatZoom(6.25), '6.3%');
    expect(parseZoom('50'), 50);
    expect(parseZoom(' 50% '), 50);
    expect(parseZoom('12,5'), 12.5);
    expect(parseZoom('0'), isNull);
    expect(parseZoom('-20'), isNull);
    expect(parseZoom('abc'), isNull);
    expect(parseZoom(''), isNull);
  });

  testWidgets(
    'the zoom control steps, takes a typed percent, and resets to fit',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync('bedabelizer-zoomctl-');
      // Larger than the pane, so fitting shrinks it below 100%.
      final image = File('${root.path}/big.png')
        ..writeAsBytesSync(_png(1600, 800));
      tester.view.physicalSize = const Size(1100, 720);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
      await tester.pumpWidget(
        BeDabelizerApp(engine: FfiEngine(background: false)),
      );
      await _until(tester, find.text('Add an operation to start.'));
      await tester.enterText(
        find.widgetWithText(TextField, 'Image path'),
        image.path,
      );
      await _until(tester, find.textContaining('1600×800 from 1600×800'));

      final picture = find.descendant(
        of: find.byKey(const Key('preview-viewer')),
        matching: find.byType(Image),
      );
      Future<Rect> drawn() async {
        for (var i = 0; i < 40; i++) {
          final rect = tester.getRect(picture.first);
          if (!rect.isEmpty) {
            return rect;
          }
          await tester.runAsync(
            () => Future<void>.delayed(const Duration(milliseconds: 50)),
          );
          await tester.pump();
        }
        fail('the picture was never drawn');
      }

      String shownPercent() => (tester.widget<Text>(
        find.descendant(
          of: find.byKey(const Key('zoom-percent')),
          matching: find.byType(Text),
        ),
      )).data!;
      double percentOf(String text) => double.parse(text.replaceAll('%', ''));

      // At fit, the percent is the picture's on-screen width over its own width.
      final fitted = await drawn();
      expect(fitted.width, lessThan(1600));
      expect(percentOf(shownPercent()), closeTo(fitted.width / 1600 * 100, 1));

      // + steps to the next zoom, about the middle of the pane.
      await tester.tap(find.byKey(const Key('zoom-in')));
      await tester.pump();
      final bigger = tester.getRect(picture.first);
      expect(bigger.width, greaterThan(fitted.width));
      expect(percentOf(shownPercent()), closeTo(bigger.width / 1600 * 100, 1));
      expect(
        (bigger.center - fitted.center).distance,
        lessThan(2),
        reason: 'it zooms about the middle, not a corner',
      );

      // - steps back down.
      await tester.tap(find.byKey(const Key('zoom-out')));
      await tester.pump();
      expect(tester.getRect(picture.first).width, lessThan(bigger.width));

      // Clicking the percent opens the popup above the control.
      await tester.tap(find.byKey(const Key('zoom-percent')));
      await tester.pump();
      await tester.pump();
      expect(find.byKey(const Key('zoom-popup')), findsOneWidget);
      expect(
        tester.getRect(find.byKey(const Key('zoom-popup'))).bottom,
        lessThanOrEqualTo(
          tester.getRect(find.byKey(const Key('zoom-control'))).top,
        ),
        reason: 'the popup sits right above the control',
      );

      // A typed zoom: 50% is 800 points across for a 1600 pixel picture.
      await tester.enterText(find.byKey(const Key('zoom-field')), '50');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(find.byKey(const Key('zoom-popup')), findsNothing);
      expect(tester.getRect(picture.first).width, closeTo(800, 1));
      expect(shownPercent(), '50%');

      // Something that is not a zoom keeps the popup open and changes nothing.
      await tester.tap(find.byKey(const Key('zoom-percent')));
      await tester.pump();
      await tester.pump();
      await tester.enterText(find.byKey(const Key('zoom-field')), 'big');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      expect(find.byKey(const Key('zoom-popup')), findsOneWidget);
      expect(tester.getRect(picture.first).width, closeTo(800, 1));

      // Escape closes it.
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(find.byKey(const Key('zoom-popup')), findsNothing);

      // A zoom past the limits stops at them.
      await tester.tap(find.byKey(const Key('zoom-percent')));
      await tester.pump();
      await tester.pump();
      await tester.enterText(find.byKey(const Key('zoom-field')), '0.001');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pump();
      final smallest = tester.getRect(picture.first);
      expect(smallest.width, closeTo(64, 0.5), reason: '64 points across');
      expect(
        tester.widget<IconButton>(find.byKey(const Key('zoom-out'))).onPressed,
        isNull,
        reason: 'it cannot zoom out further',
      );

      // Reset goes to 100%, centred where the fitted picture was.
      await tester.tap(find.byKey(const Key('zoom-percent')));
      await tester.pump();
      await tester.pump();
      await tester.tap(find.byKey(const Key('zoom-reset')));
      await tester.pump();
      expect(find.byKey(const Key('zoom-popup')), findsNothing);
      final actual = tester.getRect(picture.first);
      expect(actual.width, closeTo(1600, 1));
      expect(shownPercent(), '100%');
      expect((actual.center - fitted.center).distance, lessThan(2));

      // The Fit chip still fits it to the pane.
      await tester.tap(find.byKey(const Key('reset-view')));
      await tester.pump();
      expect(tester.getRect(picture.first), fitted);
      root.deleteSync(recursive: true);
    },
  );
}

Future<void> _until(
  WidgetTester tester,
  Finder finder, {
  bool present = true,
}) async {
  for (var i = 0; i < 80; i++) {
    await tester.pump(const Duration(milliseconds: 50));
    if (finder.evaluate().isNotEmpty == present) {
      return;
    }
  }
  fail('timed out waiting for $finder');
}

/// An opaque grey RGBA PNG.
List<int> _png(int w, int h) {
  final row = Uint8List(1 + w * 4);
  for (var x = 0; x < w; x++) {
    row.setRange(1 + x * 4, 5 + x * 4, const [150, 150, 150, 255]);
  }
  final raw = BytesBuilder();
  for (var y = 0; y < h; y++) {
    raw.add(row);
  }
  List<int> u32(int v) => [
    (v >> 24) & 255,
    (v >> 16) & 255,
    (v >> 8) & 255,
    v & 255,
  ];
  int crc(List<int> d) {
    var c = 0xffffffff;
    for (final b in d) {
      c ^= b;
      for (var k = 0; k < 8; k++) {
        c = ((c & 1) != 0 ? (0xedb88320 ^ (c >> 1)) : (c >> 1)) & 0xffffffff;
      }
    }
    return (c ^ 0xffffffff) & 0xffffffff;
  }

  List<int> chunk(String t, List<int> d) => [
    ...u32(d.length),
    ...t.codeUnits,
    ...d,
    ...u32(crc([...t.codeUnits, ...d])),
  ];
  return [
    0x89,
    0x50,
    0x4e,
    0x47,
    0x0d,
    0x0a,
    0x1a,
    0x0a,
    ...chunk('IHDR', [...u32(w), ...u32(h), 8, 6, 0, 0, 0]),
    ...chunk('IDAT', ZLibEncoder().convert(raw.toBytes())),
    ...chunk('IEND', const []),
  ];
}
