import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:bedabelizer/compare.dart';
import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/eyedropper.dart';
import 'package:bedabelizer/main.dart';
import 'package:bedabelizer/marks.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  group('reading colors', () {
    test('hex text and colors convert both ways', () {
      expect(hexOf(const Color(0xff0a0bc8)), '#0a0bc8ff');
      expect(hexOf(const Color(0x80ffffff)), '#ffffff80');
      expect(colorFromHex('#0a0bc8ff'), const Color(0xff0a0bc8));
      expect(colorFromHex('0a0bc8'), const Color(0xff0a0bc8));
      expect(colorFromHex('#fff'), const Color(0xffffffff));
      expect(colorFromHex('white'), isNull, reason: 'a swatch name is not hex');
      expect(colorFromHex('#12345'), isNull);
    });

    test(
      'the decoder reads the PNGs the engine sends, filters and all',
      () async {
        // A gradient makes the encoder use row filters other than "none".
        final root = Directory.systemTemp.createTempSync('bedabelizer-png-');
        final pixels = <int>[];
        for (var y = 0; y < 9; y++) {
          for (var x = 0; x < 13; x++) {
            pixels.addAll([x * 19, y * 27, (x * y * 7) % 256, 255 - x * 3]);
          }
        }
        File('${root.path}/g.png').writeAsBytesSync(_pngRgba(13, 9, pixels));
        final engine = FfiEngine(background: false);
        await engine.call({'op': 'new'});
        final reply = await engine.call({
          'op': 'open_image',
          'path': '${root.path}/g.png',
          'quality': 'full',
        });
        final image = decodePng(
          base64Decode(reply['preview']['png'] as String),
        )!;
        expect((image.width, image.height), (13, 9));
        for (final (x, y) in [(0, 0), (12, 0), (5, 4), (12, 8), (3, 7)]) {
          final at = (y * 13 + x) * 4;
          expect(
            image.colorAt(x, y),
            Color.fromARGB(
              pixels[at + 3],
              pixels[at],
              pixels[at + 1],
              pixels[at + 2],
            ),
            reason: 'pixel $x,$y',
          );
        }
        expect(
          image.colorAt(-5, 99),
          image.colorAt(0, 8),
          reason: 'clamped to the edge',
        );
        await engine.call({'op': 'close_image'});
        root.deleteSync(recursive: true);
      },
    );

    test('anything that is not a PNG is refused', () {
      expect(
        decodePng(Uint8List.fromList(utf8.encode('not an image'))),
        isNull,
      );
      expect(decodePng(Uint8List(0)), isNull);
    });
  });

  testWidgets(
    'the eyedropper picks a color from the image into a color setting',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync('bedabelizer-pick-');
      // Left half red, right half blue.
      final pixels = <int>[];
      for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 8; x++) {
          pixels.addAll(x < 4 ? [200, 10, 10, 255] : [10, 10, 200, 255]);
        }
      }
      final image = File('${root.path}/halves.png')
        ..writeAsBytesSync(_pngRgba(8, 4, pixels));

      tester.view.physicalSize = const Size(1100, 720);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.resetPhysicalSize);
      addTearDown(tester.view.resetDevicePixelRatio);
      await tester.pumpWidget(
        BeDabelizerApp(engine: FfiEngine(background: false)),
      );
      await _until(tester, find.text('Add an operation to start.'));

      // Pick color from a preset line, then use it to cut that color out.
      await _add(tester, 'preset', 'Color preset');
      await _add(tester, 'flip', 'Flip horizontal');

      // With no image there is nothing to pick from, so the eyedropper is off.
      await tester.tap(find.byTooltip('Options').first);
      await _until(tester, find.text('Apply'));
      expect(
        tester
            .widget<IconButton>(find.byKey(const Key('pick-color')))
            .onPressed,
        isNull,
      );
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();

      await tester.enterText(
        find.widgetWithText(TextField, 'Image path'),
        image.path,
      );
      await _until(tester, find.textContaining('8×4'));

      // Open the preset's options and reach for the eyedropper.
      await tester.tap(find.byTooltip('Options').first);
      await _until(tester, find.text('Apply'));
      expect(find.byKey(const Key('swatch-color')), findsOneWidget);
      await tester.tap(find.byKey(const Key('pick-color')));
      await _until(tester, find.byKey(const Key('picking-hint')));
      expect(
        find.text('Apply'),
        findsNothing,
        reason: 'the dialog steps aside while picking',
      );
      expect(
        find.textContaining('the original image'),
        findsOneWidget,
        reason: 'line 1 picks from the source',
      );

      // The pointer is an eyedropper with a swatch of the color under it.
      final surface = tester.getRect(
        find.byKey(const Key('eyedropper-surface')),
      );
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(location: surface.topLeft - const Offset(5, 5));
      await mouse.moveTo(surface.centerLeft + Offset(surface.width * 0.8, 0));
      await tester.pump();
      final swatch = tester.widget<Container>(
        find.byKey(const Key('eyedropper-swatch')),
      );
      expect(
        (swatch.decoration! as BoxDecoration).color,
        const Color(0xff0a0ac8),
      );

      // Click the blue half. The dialog comes back with the color filled in.
      await tester.tapAt(surface.centerLeft + Offset(surface.width * 0.8, 0));
      await _until(tester, find.text('Apply'));
      expect(find.byKey(const Key('picking-hint')), findsNothing);
      expect(find.widgetWithText(TextFormField, '#0a0ac8ff'), findsOneWidget);
      await tester.tap(find.text('Apply'));
      await _until(tester, find.textContaining('color #0a0ac8ff'));

      // Esc puts the picture back and returns to the dialog without changing the color.
      await tester.tap(find.byTooltip('Options').first);
      await _until(tester, find.text('Apply'));
      await tester.tap(find.byKey(const Key('pick-color')));
      await _until(tester, find.byKey(const Key('picking-hint')));
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await _until(tester, find.text('Apply'));
      expect(find.widgetWithText(TextFormField, '#0a0ac8ff'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();

      // A line further down picks from the picture as it reaches that line.
      await _add(tester, 'replace', 'Replace color');
      final options = find.byTooltip('Options');
      await tester.tap(options.at(2));
      await _until(tester, find.text('Apply'));
      expect(
        find.byKey(const Key('pick-from')),
        findsOneWidget,
        reason: 'every color setting gets one',
      );
      await tester.tap(find.byKey(const Key('pick-from')));
      await _until(tester, find.byKey(const Key('picking-hint')));
      expect(
        find.textContaining('the image before Replace color'),
        findsOneWidget,
      );
      // After the flip, the left of the picture is blue.
      final flipped = tester.getRect(
        find.byKey(const Key('eyedropper-surface')),
      );
      await tester.tapAt(flipped.centerLeft + Offset(flipped.width * 0.2, 0));
      await _until(tester, find.text('Apply'));
      expect(find.widgetWithText(TextFormField, '#0a0ac8ff'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();

      await mouse.removePointer();
      root.deleteSync(recursive: true);
    },
  );

  testWidgets(
    'a Point line shows a marker where its point lands on the preview',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync('bedabelizer-point-');
      final image = File('${root.path}/p.png')
        ..writeAsBytesSync(
          _pngRgba(8, 4, [
            for (var i = 0; i < 32; i++) ...[90, 90, 90, 255],
          ]),
        );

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
      await _until(tester, find.textContaining('8×4'));
      expect(find.byKey(const Key('point-marker-Point')), findsNothing);

      await _add(tester, 'point', 'Point');
      await _until(tester, find.byKey(const Key('point-marker-Point')));

      Future<void> setPoint(String x, String y) async {
        await tester.tap(find.byTooltip('Options').first);
        await _until(tester, find.text('Apply'));
        await tester.enterText(find.widgetWithText(TextFormField, 'x'), x);
        await tester.enterText(find.widgetWithText(TextFormField, 'y'), y);
        await tester.tap(find.text('Apply'));
        await _until(tester, find.textContaining('point [$x'));
        await tester.pump(const Duration(milliseconds: 400));
      }

      Offset markerCentre() {
        final marker = tester.getTopLeft(
          find.byKey(const Key('point-marker-Point')),
        );
        return marker + const Offset(11, 11);
      }

      await setPoint('6', '1');
      final picture = tester.getRect(
        find.descendant(
          of: find.byKey(const Key('preview-pane')),
          matching: find.byType(Image),
        ),
      );
      final expected =
          picture.topLeft +
          Offset(picture.width * 6.5 / 8, picture.height * 1.5 / 4);
      expect(
        (markerCentre() - expected).distance,
        lessThan(1.5),
        reason: 'the centre of pixel 6,1',
      );
      expect(find.text('Point'), findsWidgets);

      // A point off the picture is pinned to the edge and says so.
      await setPoint('50', '2');
      expect(find.text('Point (outside)'), findsOneWidget);
      expect(
        markerCentre().dx,
        closeTo(picture.left + picture.width * 7.5 / 8, 1.5),
      );

      // Selecting another line hides the marker, and selecting the Point line shows it again.
      await _add(tester, 'flip', 'Flip horizontal');
      await _until(
        tester,
        find.byKey(const Key('point-marker-Point')),
        present: false,
      );
      await tester.tap(find.text('Point').first);
      await _until(tester, find.byKey(const Key('point-marker-Point')));

      root.deleteSync(recursive: true);
    },
  );

  testWidgets(
    'dragging the point marker moves the point and leaves the view where it was',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync('bedabelizer-drag-');
      final image = File('${root.path}/d.png')
        ..writeAsBytesSync(
          _pngRgba(10, 5, [
            for (var i = 0; i < 50; i++) ...[90, 90, 90, 255],
          ]),
        );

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
      await _until(tester, find.textContaining('10×5'));
      await _add(tester, 'point', 'Point');
      await _until(tester, find.byKey(const Key('point-marker-Point')));
      await tester.pump(const Duration(milliseconds: 400));

      final picture = tester.getRect(
        find.descendant(
          of: find.byKey(const Key('preview-pane')),
          matching: find.byType(Image),
        ),
      );
      Offset pixelCentre(double x, double y) =>
          picture.topLeft +
          Offset(
            picture.width * (x + 0.5) / 10,
            picture.height * (y + 0.5) / 5,
          );

      // Grab the crosshair a little off its centre and drop it over pixel 7,3.
      final grab =
          tester.getTopLeft(find.byKey(const Key('point-marker-Point'))) +
          const Offset(13, 9);
      final offset = grab - pixelCentre(0, 0);
      final gesture = await tester.startGesture(
        grab,
        kind: PointerDeviceKind.mouse,
      );
      await gesture.moveTo(pixelCentre(4, 2) + offset);
      await tester.pump();
      // While held, the marker follows without waiting for the engine.
      final held =
          tester.getTopLeft(find.byKey(const Key('point-marker-Point'))) +
          const Offset(11, 11);
      expect((held - pixelCentre(4, 2)).distance, lessThan(1.5));
      await gesture.moveTo(pixelCentre(7, 3) + offset);
      await gesture.up();
      await _until(tester, find.textContaining('point [7.0, 3.0]'));
      await tester.pump(const Duration(milliseconds: 400));

      final dropped =
          tester.getTopLeft(find.byKey(const Key('point-marker-Point'))) +
          const Offset(11, 11);
      expect(
        (dropped - pixelCentre(7, 3)).distance,
        lessThan(1.5),
        reason: 'the marker stays where it was dropped',
      );
      final after = tester.getRect(
        find.descendant(
          of: find.byKey(const Key('preview-pane')),
          matching: find.byType(Image),
        ),
      );
      expect(after, picture, reason: 'the drag moved the point, not the view');

      // Dragging past the edge stops at the last pixel.
      final edge =
          tester.getTopLeft(find.byKey(const Key('point-marker-Point'))) +
          const Offset(11, 11);
      final out = await tester.startGesture(
        edge,
        kind: PointerDeviceKind.mouse,
      );
      await out.moveTo(picture.bottomRight + const Offset(200, 200));
      await out.up();
      await _until(tester, find.textContaining('point [9.0, 4.0]'));

      // One drag is one undo step.
      await tester.tap(find.byTooltip('Undo'));
      await _until(tester, find.textContaining('point [7.0, 3.0]'));

      root.deleteSync(recursive: true);
    },
  );

  testWidgets(
    'a crop box is drawn over the picture it cuts and can be moved and resized',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync('bedabelizer-box-');
      final image = File('${root.path}/b.png')
        ..writeAsBytesSync(
          _pngRgba(200, 100, [
            for (var i = 0; i < 20000; i++) ...[90, 90, 90, 255],
          ]),
        );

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
      await _until(tester, find.textContaining('200×100'));

      await _add(tester, 'crop (pixels)', 'Crop (pixels)');
      await tester.tap(find.byTooltip('Options').first);
      await _until(tester, find.text('Apply'));
      for (final (field, value) in [
        ('x', '20'),
        ('y', '10'),
        ('w', '80'),
        ('h', '40'),
      ]) {
        await tester.enterText(
          find.widgetWithText(TextFormField, field),
          value,
        );
      }
      await tester.tap(find.text('Apply'));
      await _until(
        tester,
        find.textContaining('rect [20.0, 10.0, 80.0, 40.0]'),
      );
      await tester.pump(const Duration(milliseconds: 400));

      // The whole picture is shown with the box on it, not the cropped result.
      await _until(tester, find.byKey(const Key('box-outline-Box')));
      expect(find.textContaining('before Crop (pixels)'), findsOneWidget);
      expect(find.textContaining('200×100 from 200×100'), findsOneWidget);
      final picture = tester.getRect(
        find.descendant(
          of: find.byKey(const Key('preview-pane')),
          matching: find.byType(Image),
        ),
      );
      Offset at(double x, double y) =>
          picture.topLeft +
          Offset(picture.width * x / 200, picture.height * y / 100);
      final outline = tester.getRect(find.byKey(const Key('box-Box-move')));
      expect((outline.topLeft - at(20, 10)).distance, lessThan(1.5));
      expect((outline.bottomRight - at(100, 50)).distance, lessThan(1.5));

      // Pull the bottom right corner out to pixel 14,8.
      final corner = tester.getCenter(
        find.byKey(const Key('box-Box-bottomRight')),
      );
      final resize = await tester.startGesture(
        corner,
        kind: PointerDeviceKind.mouse,
      );
      await resize.moveTo(corner + (at(140, 80) - at(100, 50)));
      await tester.pump();
      final held = tester.getRect(find.byKey(const Key('box-Box-move')));
      expect(
        (held.bottomRight - at(140, 80)).distance,
        lessThan(1.5),
        reason: 'follows while held',
      );
      await resize.up();
      await _until(
        tester,
        find.textContaining('rect [20.0, 10.0, 120.0, 70.0]'),
      );

      // Drag the inside to move it. It cannot leave the picture.
      final inside = tester.getCenter(find.byKey(const Key('box-Box-move')));
      final move = await tester.startGesture(
        inside,
        kind: PointerDeviceKind.mouse,
      );
      await move.moveTo(inside + (at(400, 400) - at(0, 0)));
      await move.up();
      await _until(
        tester,
        find.textContaining('rect [80.0, 30.0, 120.0, 70.0]'),
      );
      final after = tester.getRect(
        find.descendant(
          of: find.byKey(const Key('preview-pane')),
          matching: find.byType(Image),
        ),
      );
      expect(
        after,
        picture,
        reason: 'dragging the box moves the box, not the view',
      );

      // "Show result" shows the cropped picture, without the box.
      await tester.tap(find.byKey(const Key('show-result')));
      await _until(tester, find.textContaining('120×70 from 200×100'));
      expect(find.byKey(const Key('box-outline-Box')), findsNothing);
      await tester.tap(find.byKey(const Key('show-result')));
      await _until(tester, find.byKey(const Key('box-outline-Box')));

      // A box stored as percent is drawn in the right place too.
      await _add(tester, 'crop (percent)', 'Crop (percent)');
      await tester.tap(find.byTooltip('Options').last);
      await _until(tester, find.text('Apply'));
      for (final (field, value) in [
        ('x', '25'),
        ('y', '50'),
        ('w', '50'),
        ('h', '50'),
      ]) {
        await tester.enterText(
          find.widgetWithText(TextFormField, field),
          value,
        );
      }
      await tester.tap(find.text('Apply'));
      await _until(
        tester,
        find.textContaining('rect [25.0, 50.0, 50.0, 50.0]'),
      );
      await tester.pump(const Duration(milliseconds: 400));
      await _until(tester, find.textContaining('120×70 from 200×100'));
      final cropped = tester.getRect(
        find.descendant(
          of: find.byKey(const Key('preview-pane')),
          matching: find.byType(Image),
        ),
      );
      final percentBox = tester.getRect(find.byKey(const Key('box-Box-move')));
      expect(
        (percentBox.topLeft -
                (cropped.topLeft +
                    Offset(cropped.width * 0.25, cropped.height * 0.5)))
            .distance,
        lessThan(1.5),
      );

      root.deleteSync(recursive: true);
    },
  );

  testWidgets(
    'a small box can still be moved from its inside and resized from its corners',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync('bedabelizer-smallbox-');
      final image = File('${root.path}/s.png')
        ..writeAsBytesSync(
          _pngRgba(40, 20, [
            for (var i = 0; i < 800; i++) ...[90, 90, 90, 255],
          ]),
        );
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
      await _add(tester, 'crop (pixels)', 'Crop (pixels)');
      await tester.tap(find.byTooltip('Options').first);
      await _until(tester, find.text('Apply'));
      for (final (field, value) in [
        ('x', '4'),
        ('y', '4'),
        ('w', '10'),
        ('h', '8'),
      ]) {
        await tester.enterText(
          find.widgetWithText(TextFormField, field),
          value,
        );
      }
      await tester.tap(find.text('Apply'));
      await _until(tester, find.textContaining('rect [4.0, 4.0, 10.0, 8.0]'));
      await _until(tester, find.byKey(const Key('box-outline-Box')));
      await tester.pump(const Duration(milliseconds: 400));

      // At this size one pixel is one point on screen, and the box is smaller than three
      // handles, so the handles sit outside it.
      final inside = tester.getCenter(find.byKey(const Key('box-Box-move')));
      final move = await tester.startGesture(
        inside,
        kind: PointerDeviceKind.mouse,
      );
      await move.moveTo(inside + const Offset(6, 2));
      await move.up();
      await _until(tester, find.textContaining('rect [10.0, 6.0, 10.0, 8.0]'));
      await tester.pump(const Duration(milliseconds: 400));

      final corner = tester.getCenter(
        find.byKey(const Key('box-Box-bottomRight')),
      );
      final resize = await tester.startGesture(
        corner,
        kind: PointerDeviceKind.mouse,
      );
      await resize.moveTo(corner + const Offset(5, 3));
      await resize.up();
      await _until(tester, find.textContaining('rect [10.0, 6.0, 15.0, 11.0]'));

      root.deleteSync(recursive: true);
    },
  );

  testWidgets(
    'a selected selection line tints its pixels red, and the tint can be switched off',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync('bedabelizer-tint-');
      // Left half black, right half white.
      final pixels = <int>[];
      for (var y = 0; y < 50; y++) {
        for (var x = 0; x < 100; x++) {
          pixels.addAll(x < 50 ? [0, 0, 0, 255] : [255, 255, 255, 255]);
        }
      }
      final image = File('${root.path}/t.png')
        ..writeAsBytesSync(_pngRgba(100, 50, pixels));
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
      await _until(tester, find.textContaining('100×50'));
      expect(
        find.byKey(const Key('show-selection')),
        findsNothing,
        reason: 'nothing is selected yet',
      );

      // Select the white half by color.
      await _add(tester, 'preset', 'Color preset');
      await _add(tester, 'color range', 'Select color range');
      await _until(tester, find.byKey(const Key('show-selection')));
      await tester.pump(const Duration(milliseconds: 400));

      SampledImage shown() {
        final picture = tester.widget<Image>(
          find.descendant(
            of: find.byKey(const Key('preview-pane')),
            matching: find.byType(Image),
          ),
        );
        return decodePng((picture.image as MemoryImage).bytes)!;
      }

      final tinted = shown();
      final white = tinted.colorAt(80, 20);
      expect((white.r * 255).round(), 255);
      expect(
        (white.g * 255).round(),
        lessThan(200),
        reason: 'the selected white pixels are tinted red',
      );
      expect(
        tinted.colorAt(20, 20),
        const Color(0xff000000),
        reason: 'black is not selected',
      );

      await tester.tap(find.byKey(const Key('show-selection')));
      await tester.pump(const Duration(milliseconds: 600));
      expect(
        shown().colorAt(80, 20),
        const Color(0xffffffff),
        reason: 'tint switched off',
      );

      // A line that reads the selection shows it too. A line with no selection shows no chip.
      await tester.tap(find.byKey(const Key('show-selection')));
      await tester.pump(const Duration(milliseconds: 300));
      await _add(tester, 'invert_color', 'Invert (color only)');
      await _until(tester, find.byKey(const Key('show-selection')));
      await tester.tap(find.text('Color preset').first);
      await _until(
        tester,
        find.byKey(const Key('show-selection')),
        present: false,
      );

      root.deleteSync(recursive: true);
    },
  );

  testWidgets('a line whose input comes from another line says so', (
    tester,
  ) async {
    final engine = FfiEngine(background: false);
    await engine.call({'op': 'new'});
    await engine.call({'op': 'close_image'});
    tester.view.physicalSize = const Size(1100, 720);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    await tester.pumpWidget(
      BeDabelizerApp(engine: FfiEngine(background: false)),
    );
    await _until(tester, find.text('Add an operation to start.'));
    await _add(tester, 'preset', 'Color preset');
    await _add(tester, 'extend canvas (pixels)', 'Extend canvas (pixels)');
    await _until(tester, find.textContaining('color from Color preset'));

    // The set color stays set after a selection uses it, so the Extend line keeps taking it.
    await tester.tap(find.text('Color preset').first);
    await tester.pump(const Duration(milliseconds: 200));
    await _add(tester, 'color range', 'Select color range');
    await _until(tester, find.textContaining('tolerance'));
    String extendSummary() => find
        .textContaining('left ')
        .evaluate()
        .map((element) => (element.widget as Text).data ?? '')
        .single;
    expect(extendSummary(), contains('color from Color preset'));
    expect(
      find.textContaining('color from Color preset'),
      findsNWidgets(2),
      reason: 'the selection line and the Extend line both take it',
    );
  });

  testWidgets('what a find line found is drawn over the preview', (
    tester,
  ) async {
    final engine = FfiEngine(background: false);
    await engine.call({'op': 'new'});
    await engine.call({'op': 'close_image'});
    final root = Directory.systemTemp.createTempSync('bedabelizer-marks-');
    // Left half dark, right half light.
    final image = File('${root.path}/m.png')
      ..writeAsBytesSync(
        _pngRgba(40, 20, [
          for (var i = 0; i < 800; i++)
            ...(i % 40 < 20 ? [20, 20, 20, 255] : [230, 230, 230, 255]),
        ]),
      );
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
    expect(find.byKey(const Key('preview-marks')), findsNothing);
    await _add(tester, 'find regions', 'Find regions');
    await _until(tester, find.byKey(const Key('preview-marks')));
    final paint = tester.widget<CustomPaint>(
      find.byKey(const Key('preview-marks')),
    );
    final marks = (paint.painter! as MarksPainter).marks;
    // The dark half is the one region found.
    expect(marks.boxes, [const Rect.fromLTWH(0, 0, 20, 20)]);
    expect(marks.points, isEmpty);
    await engine.call({'op': 'new'});
    root.deleteSync(recursive: true);
  });

  testWidgets('compare lets you pick the before and after lines', (
    tester,
  ) async {
    final engine = FfiEngine(background: false);
    await engine.call({'op': 'new'});
    await engine.call({'op': 'close_image'});
    final root = Directory.systemTemp.createTempSync('bedabelizer-pick-lines-');
    final image = File('${root.path}/c.png')
      ..writeAsBytesSync(
        _pngRgba(40, 20, [
          for (var i = 0; i < 800; i++) ...[200, 40, 40, 255],
        ]),
      );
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
    await _add(tester, 'invert (color', 'Invert (color only)');
    await _add(tester, 'invert (color', 'Invert (color only)');
    await _until(tester, find.byKey(const Key('compare')));
    await tester.tap(find.byKey(const Key('compare')));
    await _until(tester, find.byKey(const Key('compare-view')));
    await _until(tester, find.byKey(const Key('compare-before-line')));
    await tester.pump(const Duration(milliseconds: 400));
    Color side(String key) => decodePng(
      (tester.widget<Image>(find.byKey(Key(key))).image as MemoryImage).bytes,
    )!.colorAt(5, 5);
    // Before is the original, after is the last line: two inversions give the original.
    expect(side('compare-before'), const Color(0xffc82828));
    expect(side('compare-after'), const Color(0xffc82828));

    // After line 1: one inversion.
    await tester.tap(find.byKey(const Key('compare-after-line')));
    await tester.pump(const Duration(milliseconds: 400));
    await tester.tap(find.textContaining('After line 1').last);
    await tester.pump(const Duration(milliseconds: 100));
    await _until(tester, find.byKey(const Key('compare-view')));
    await tester.pump(const Duration(milliseconds: 600));
    expect(side('compare-after'), const Color(0xff37d7d7));
    expect(side('compare-before'), const Color(0xffc82828));

    // Before line 1 too: both sides the same.
    await tester.tap(find.byKey(const Key('compare-before-line')));
    await tester.pump(const Duration(milliseconds: 400));
    await tester.tap(find.textContaining('After line 1').last);
    await tester.pump(const Duration(milliseconds: 100));
    await _until(tester, find.byKey(const Key('compare-view')));
    await tester.pump(const Duration(milliseconds: 600));
    expect(side('compare-before'), const Color(0xff37d7d7));
  });

  testWidgets(
    'compare slides between the picture before the selected line and its result',
    (tester) async {
      final engine = FfiEngine(background: false);
      await engine.call({'op': 'new'});
      await engine.call({'op': 'close_image'});
      final root = Directory.systemTemp.createTempSync('bedabelizer-compare-');
      final image = File('${root.path}/c.png')
        ..writeAsBytesSync(
          _pngRgba(40, 20, [
            for (var i = 0; i < 800; i++) ...[200, 40, 40, 255],
          ]),
        );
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
      await _add(tester, 'invert (color', 'Invert (color only)');
      await _until(tester, find.byKey(const Key('compare')));
      expect(find.byKey(const Key('compare-view')), findsNothing);

      await tester.tap(find.byKey(const Key('compare')));
      await _until(tester, find.byKey(const Key('compare-view')));
      await tester.pump(const Duration(milliseconds: 400));
      final before = decodePng(
        (tester.widget<Image>(find.byKey(const Key('compare-before'))).image
                as MemoryImage)
            .bytes,
      )!;
      final after = decodePng(
        (tester.widget<Image>(find.byKey(const Key('compare-after'))).image
                as MemoryImage)
            .bytes,
      )!;
      expect(before.colorAt(5, 5), const Color(0xffc82828), reason: 'original');
      expect(after.colorAt(5, 5), const Color(0xff37d7d7), reason: 'inverted');

      CompareView view() =>
          tester.widget<CompareView>(find.byKey(const Key('compare-view')));
      expect(view().split, 0.5);
      Rect picture() => tester.getRect(find.byKey(const Key('compare-view')));
      double lineX() =>
          tester.getCenter(find.byKey(const Key('compare-line'))).dx;
      expect(
        lineX(),
        closeTo(picture().center.dx, 1),
        reason: 'the line starts in the middle of the picture',
      );
      expect(
        tester.getRect(find.byKey(const Key('compare-after'))),
        picture(),
        reason: 'the reveal covers exactly the picture',
      );
      // Drag the line most of the way right.
      final rect = tester.getRect(find.byKey(const Key('compare-view')));
      final line = tester.getCenter(find.byKey(const Key('compare-line')));
      final drag = await tester.startGesture(
        line,
        kind: PointerDeviceKind.mouse,
      );
      await drag.moveTo(Offset(rect.left + rect.width * 0.75, line.dy));
      await drag.up();
      await tester.pump();
      expect(view().split, closeTo(0.75, 0.02));
      // A click elsewhere moves it there.
      await tester.tapAt(Offset(rect.left + rect.width * 0.2, rect.center.dy));
      await tester.pump();
      expect(view().split, closeTo(0.2, 0.02));

      await tester.tap(find.byKey(const Key('compare')));
      await _until(
        tester,
        find.byKey(const Key('compare-view')),
        present: false,
      );
      // Switched on again, it starts in the middle, not where it was left.
      await tester.tap(find.byKey(const Key('compare')));
      await _until(tester, find.byKey(const Key('compare-view')));
      await tester.pump(const Duration(milliseconds: 400));
      expect(view().split, 0.5);
      expect(lineX(), closeTo(picture().center.dx, 1));
      await engine.call({'op': 'new'});
      root.deleteSync(recursive: true);
    },
  );

  testWidgets('compare explains itself on a line that changes the size', (
    tester,
  ) async {
    final engine = FfiEngine(background: false);
    await engine.call({'op': 'new'});
    await engine.call({'op': 'close_image'});
    final root = Directory.systemTemp.createTempSync('bedabelizer-compare2-');
    final image = File('${root.path}/c.png')
      ..writeAsBytesSync(
        _pngRgba(40, 20, [
          for (var i = 0; i < 800; i++) ...[90, 90, 90, 255],
        ]),
      );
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
    await _add(tester, 'aspect ratio', 'Crop (aspect ratio)');
    await _until(tester, find.byKey(const Key('compare')));
    await tester.tap(find.byKey(const Key('compare')));
    await _until(tester, find.byKey(const Key('compare-note')));
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.byKey(const Key('compare-view')), findsNothing);
    await engine.call({'op': 'new'});
    root.deleteSync(recursive: true);
  });
}

Future<void> _add(WidgetTester tester, String query, String name) async {
  await tester.tap(find.byKey(const Key('add-operation')));
  await _until(tester, find.byKey(const Key('catalog-search')));
  await tester.enterText(find.byKey(const Key('catalog-search')), query);
  await tester.pump();
  await tester.tap(find.text(name).last);
  await _until(tester, find.text('Add operation'), present: false);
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
  final texts = find
      .byType(Text)
      .evaluate()
      .map((e) => (e.widget as Text).data)
      .whereType<String>();
  fail('timed out waiting for $finder\nvisible text: ${texts.join(' | ')}');
}

/// An RGBA PNG with no row filters.
List<int> _pngRgba(int width, int height, List<int> rgba) {
  final raw = BytesBuilder();
  for (var y = 0; y < height; y++) {
    raw.addByte(0);
    raw.add(rgba.sublist(y * width * 4, (y + 1) * width * 4));
  }
  List<int> u32(int v) => [
    (v >> 24) & 0xff,
    (v >> 16) & 0xff,
    (v >> 8) & 0xff,
    v & 0xff,
  ];
  int crc(List<int> data) {
    var c = 0xffffffff;
    for (final b in data) {
      c ^= b;
      for (var k = 0; k < 8; k++) {
        c = ((c & 1) != 0 ? (0xedb88320 ^ (c >> 1)) : (c >> 1)) & 0xffffffff;
      }
    }
    return (c ^ 0xffffffff) & 0xffffffff;
  }

  List<int> chunk(String tag, List<int> data) {
    final type = tag.codeUnits;
    return [
      ...u32(data.length),
      ...type,
      ...data,
      ...u32(crc([...type, ...data])),
    ];
  }

  return [
    0x89,
    0x50,
    0x4e,
    0x47,
    0x0d,
    0x0a,
    0x1a,
    0x0a,
    ...chunk('IHDR', [...u32(width), ...u32(height), 8, 6, 0, 0, 0]),
    ...chunk('IDAT', ZLibEncoder().convert(raw.toBytes())),
    ...chunk('IEND', const []),
  ];
}
