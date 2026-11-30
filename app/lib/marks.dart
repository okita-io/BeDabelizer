import 'package:material_ui/material_ui.dart';

/// What a find line found, from the preview reply: points, lines and boxes in the line's
/// own pixels, like every other coordinate the engine reports.
class PreviewMarks {
  const PreviewMarks({
    this.points = const [],
    this.lines = const [],
    this.boxes = const [],
  });

  /// Read `preview['marks']`. Anything malformed is left out.
  factory PreviewMarks.fromJson(Object? json) {
    if (json is! Map) {
      return empty;
    }
    List<List<double>> numbers(Object? list, int count) => [
      if (list is List)
        for (final item in list)
          if (item is List &&
              item.length >= count &&
              item.take(count).every((v) => v is num))
            [for (final v in item.take(count)) (v as num).toDouble()],
    ];
    return PreviewMarks(
      points: [for (final p in numbers(json['points'], 2)) Offset(p[0], p[1])],
      lines: [
        for (final l in numbers(json['lines'], 4))
          (Offset(l[0], l[1]), Offset(l[2], l[3])),
      ],
      boxes: [
        for (final b in numbers(json['boxes'], 4))
          Rect.fromLTWH(b[0], b[1], b[2], b[3]),
      ],
    );
  }

  static const empty = PreviewMarks();

  final List<Offset> points;
  final List<(Offset, Offset)> lines;
  final List<Rect> boxes;

  bool get isEmpty => points.isEmpty && lines.isEmpty && boxes.isEmpty;

  int get count => points.length + lines.length + boxes.length;
}

/// Draws marks over the picture. `toScreen` turns line pixels into screen pixels. Strokes
/// stay one screen pixel wide at any zoom, with a dark edge so they show on any picture.
class MarksPainter extends CustomPainter {
  MarksPainter(this.marks, this.toScreen, this.color);

  final PreviewMarks marks;
  final double toScreen;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.clipRect(Offset.zero & size);
    final halo = Paint()
      ..color = Colors.black.withValues(alpha: 0.6)
      ..style = PaintingStyle.stroke
      ..strokeWidth = 3;
    final stroke = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.5;
    void both(void Function(Paint paint) draw) {
      draw(halo);
      draw(stroke);
    }

    Offset at(Offset p) => p * toScreen;
    for (final box in marks.boxes) {
      final rect = Rect.fromLTRB(
        box.left * toScreen,
        box.top * toScreen,
        box.right * toScreen,
        box.bottom * toScreen,
      );
      both((paint) => canvas.drawRect(rect, paint));
    }
    for (final (a, b) in marks.lines) {
      both((paint) => canvas.drawLine(at(a), at(b), paint));
    }
    for (final point in marks.points) {
      // The centre of the pixel the point names.
      final c = at(point + const Offset(0.5, 0.5));
      both((paint) => canvas.drawCircle(c, 4, paint));
    }
  }

  @override
  bool shouldRepaint(MarksPainter old) =>
      old.marks != marks || old.toScreen != toScreen || old.color != color;
}
