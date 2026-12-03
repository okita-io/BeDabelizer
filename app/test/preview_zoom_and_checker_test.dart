import 'dart:io';
import 'dart:typed_data';

import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/main.dart';
import 'package:bedabelizer/preview_backdrop.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  group('checker squares', () {
    test('never reach past the edge, whatever the size', () {
      for (final size in const [
        Size(25, 15),
        Size(7, 3),
        Size(20, 20),
        Size(703.5, 481.25),
      ]) {
        final bounds = Offset.zero & size;
        final squares = checkerSquares(size, 10);
        // A size under two squares wide has no dark square in its first row and column.
        if (size.width > 10 && size.height > 10) {
          expect(squares, isNotEmpty, reason: '$size');
        }
        for (final rect in squares) {
          expect(
            rect.left >= bounds.left &&
                rect.top >= bounds.top &&
                rect.right <= bounds.right + 1e-9 &&
                rect.bottom <= bounds.bottom + 1e-9,
            isTrue,
            reason: '$rect is outside $size',
          );
        }
      }
    });

    test(
      'a square at the edge is cut to fit and the pattern still alternates',
      () {
        final squares = checkerSquares(const Size(25, 15), 10);
        // Row 0 has the dark square at column 1; row 1 at columns 0 and 2.
        expect(squares, contains(const Rect.fromLTWH(10, 0, 10, 10)));
        expect(squares, contains(const Rect.fromLTWH(0, 10, 10, 5)));
        expect(squares, contains(const Rect.fromLTWH(20, 10, 5, 5)));
        expect(squares, hasLength(3));
      },
    );
  });

  testWidgets(
    'the checkerboard covers exactly the picture, and the view zooms out to 64 points',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync('bedabelizer-zoom-');
      // A wide, partly transparent picture whose size is not a multiple of the squares.
      final image = File('${root.path}/wide.png')
        ..writeAsBytesSync(_png(437, 203));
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
      await _until(tester, find.textContaining('437×203'));
      await tester.pump(const Duration(milliseconds: 500));

      final picture = find.descendant(
        of: find.byKey(const Key('preview-viewer')),
        matching: find.byType(Image),
      );
      final checker = find.byType(CheckerboardBackground);
      Rect rectOf(Finder finder) => tester.getRect(finder.first);
      // The picture is decoded on the real clock; until then it has no size.
      for (var i = 0; i < 40 && rectOf(picture).isEmpty; i++) {
        await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 50)),
        );
        await tester.pump();
      }
      expect(rectOf(picture).isEmpty, isFalse, reason: 'the picture was drawn');
      expect(
        rectOf(checker),
        rectOf(picture),
        reason: 'the checkerboard sits exactly under the picture',
      );

      final viewer = tester.widget<InteractiveViewer>(
        find.byKey(const Key('preview-viewer')),
      );
      final shownAtFit = rectOf(picture);
      final longest = shownAtFit.width > shownAtFit.height
          ? shownAtFit.width
          : shownAtFit.height;
      expect(viewer.minScale, closeTo(64 / longest, 1e-6));

      // Scroll the wheel far further than needed. The picture stops at 64 points across.
      final pointer = TestPointer(1, PointerDeviceKind.mouse);
      await tester.sendEventToBinding(pointer.hover(shownAtFit.center));
      for (var i = 0; i < 30; i++) {
        await tester.sendEventToBinding(pointer.scroll(const Offset(0, 300)));
        await tester.pump();
      }
      final small = rectOf(picture);
      final smallLongest = small.width > small.height
          ? small.width
          : small.height;
      expect(smallLongest, closeTo(64, 0.5));
      expect(
        rectOf(checker),
        small,
        reason: 'zoomed out, the checkerboard still stops at the picture',
      );
      expect(
        shownAtFit.contains(small.center),
        isTrue,
        reason: 'it shrinks where it was, not into the top left corner',
      );

      // Fit brings it back.
      await tester.tap(find.byKey(const Key('reset-view')));
      await tester.pump();
      expect(rectOf(picture), shownAtFit);
      root.deleteSync(recursive: true);
    },
  );

  testWidgets('a picture already smaller than 64 points does not zoom out', (
    tester,
  ) async {
    final engine = FfiEngine(background: false);
    await engine.call({'op': 'new'});
    await engine.call({'op': 'close_image'});
    final root = Directory.systemTemp.createTempSync('bedabelizer-zoom-small-');
    final image = File('${root.path}/tiny.png')..writeAsBytesSync(_png(40, 20));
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
    await _until(tester, find.textContaining('40×20'));
    final viewer = tester.widget<InteractiveViewer>(
      find.byKey(const Key('preview-viewer')),
    );
    expect(viewer.minScale, 1);
    root.deleteSync(recursive: true);
  });
}

Future<void> _until(
  WidgetTester tester,
  Finder finder, {
  bool present = true,
}) async {
  for (var i = 0; i < 60; i++) {
    await tester.pump(const Duration(milliseconds: 50));
    if (finder.evaluate().isNotEmpty == present) {
      return;
    }
  }
  fail('timed out waiting for $finder');
}

/// An RGBA PNG: the left half transparent, the right half opaque grey.
List<int> _png(int w, int h) {
  final raw = BytesBuilder();
  for (var y = 0; y < h; y++) {
    raw.addByte(0);
    for (var x = 0; x < w; x++) {
      raw.add(x < w ~/ 2 ? const [0, 0, 0, 0] : const [200, 200, 200, 255]);
    }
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
