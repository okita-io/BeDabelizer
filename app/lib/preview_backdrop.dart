import 'package:material_ui/material_ui.dart';

/// Checker squares for transparent preview areas when no backdrop color is set.
class CheckerboardBackground extends StatelessWidget {
  const CheckerboardBackground({this.square = 10, super.key});

  final double square;

  static const _light = Color(0xFFCCCCCC);
  static const _dark = Color(0xFF999999);

  @override
  Widget build(BuildContext context) {
    return CustomPaint(
      painter: _CheckerboardPainter(square: square, light: _light, dark: _dark),
      child: const SizedBox.expand(),
    );
  }
}

/// The dark squares of a checkerboard over [size], starting at the top left. Squares at the
/// right and bottom edges are cut to fit, so nothing is drawn outside [size]: a painter does
/// not clip, and full squares there would show past the picture's edge.
@visibleForTesting
List<Rect> checkerSquares(Size size, double square) {
  if (square <= 0 || size.isEmpty) {
    return const [];
  }
  final bounds = Offset.zero & size;
  final cols = (size.width / square).ceil();
  final rows = (size.height / square).ceil();
  return [
    for (var row = 0; row < rows; row++)
      for (var col = 0; col < cols; col++)
        if ((row + col).isOdd)
          Rect.fromLTWH(
            col * square,
            row * square,
            square,
            square,
          ).intersect(bounds),
  ];
}

class _CheckerboardPainter extends CustomPainter {
  _CheckerboardPainter({
    required this.square,
    required this.light,
    required this.dark,
  });

  final double square;
  final Color light;
  final Color dark;

  @override
  void paint(Canvas canvas, Size size) {
    final lightPaint = Paint()..color = light;
    final darkPaint = Paint()..color = dark;
    canvas.drawRect(Offset.zero & size, lightPaint);
    for (final rect in checkerSquares(size, square)) {
      canvas.drawRect(rect, darkPaint);
    }
  }

  @override
  bool shouldRepaint(_CheckerboardPainter old) =>
      old.square != square || old.light != light || old.dark != dark;
}

/// Puts a checkerboard or solid fill behind [child] so alpha holes are visible.
class PreviewOnBackdrop extends StatelessWidget {
  const PreviewOnBackdrop({required this.child, this.fill, super.key});

  final Widget child;

  /// When set, transparent pixels show this color. When null, a checkerboard is used.
  final Color? fill;

  @override
  Widget build(BuildContext context) {
    return Stack(
      fit: StackFit.passthrough,
      children: [
        // Clipped as well, so the backdrop can never show past the picture's edge.
        Positioned.fill(
          child: ClipRect(
            child: fill != null
                ? ColoredBox(color: fill!)
                : const CheckerboardBackground(),
          ),
        ),
        child,
      ],
    );
  }
}
