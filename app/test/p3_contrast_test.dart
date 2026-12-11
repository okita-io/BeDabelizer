import 'dart:math' as math;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'p2_helpers.dart';

double _lum(Color c) {
  double ch(double v) =>
      v <= 0.03928 ? v / 12.92 : math.pow((v + 0.055) / 1.055, 2.4).toDouble();
  return 0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b);
}

/// WCAG contrast of [fg] painted over [bg]. [fg] may be translucent.
double contrast(Color fg, Color bg) {
  final over = Color.alphaBlend(fg, bg);
  final a = _lum(over) + 0.05;
  final b = _lum(bg) + 0.05;
  return math.max(a, b) / math.min(a, b);
}

/// The colour [finder]'s text is painted in, as the widget tree resolves it.
Color textColor(WidgetTester tester, Finder finder) {
  final text = tester.widget<Text>(finder);
  final style = DefaultTextStyle.of(tester.element(finder)).style
      .merge(text.style);
  return style.color!;
}

/// The colour painted right behind [finder]: the nearest Material or ColoredBox above it.
Color paintedBehind(WidgetTester tester, Finder finder) {
  final element = tester.element(finder);
  Color? found;
  element.visitAncestorElements((e) {
    final w = e.widget;
    if (w is Material &&
        w.color != null &&
        w.color != const Color(0x00000000)) {
      found = w.color;
      return false;
    }
    if (w is ColoredBox) {
      found = w.color;
      return false;
    }
    return true;
  });
  return found!;
}

void main() {
  for (final brightness in Brightness.values) {
    testWidgets(
      'secondary text and the disabled Run label pass WCAG AA in the ${brightness.name} theme',
      (tester) async {
        tester.platformDispatcher.platformBrightnessTestValue = brightness;
        addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
        final root = await startApp(tester);
        await openImage(tester, root);
        await addOperation(tester, 'flip', 'Flip horizontal');
        await addOperation(tester, 'flip', 'Flip vertical');

        final subtitle = find.descendant(
          of: find.byWidgetPredicate(
            (w) => w.key.toString().startsWith("[<'summary-tip-"),
          ),
          matching: find.byType(Text),
        );
        expect(subtitle, findsNWidgets(2));
        final rows = <String, double>{
          for (var i = 0; i < 2; i++)
            'row summary $i': contrast(
              textColor(tester, subtitle.at(i)),
              paintedBehind(tester, subtitle.at(i)),
            ),
        };

        // Run is disabled: no input folder. Its label over its own fill over the pane.
        final run = tester.widget<FilledButton>(
          find.byKey(const Key('run-batch')),
        );
        expect(run.onPressed, isNull);
        final pane = Theme.of(
          tester.element(find.byKey(const Key('run-batch'))),
        ).colorScheme.surface;
        final fill = Color.alphaBlend(
          run.style!.backgroundColor!.resolve({WidgetState.disabled})!,
          pane,
        );
        rows['disabled Run'] = contrast(
          run.style!.foregroundColor!.resolve({WidgetState.disabled})!,
          fill,
        );

        final hint = find.textContaining('Run processes a folder');
        if (hint.evaluate().isNotEmpty) {
          rows['footer hint'] = contrast(
            textColor(tester, hint.first),
            Theme.of(tester.element(hint.first)).scaffoldBackgroundColor,
          );
        }
        rows.forEach((name, ratio) {
          expect(ratio, greaterThanOrEqualTo(4.5), reason: '$name is $ratio:1');
        });
      },
    );
  }
}
