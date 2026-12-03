import 'dart:io';
import 'dart:typed_data';

import 'package:material_ui/material_ui.dart';

/// Pixels of a decoded preview, for reading colors under the pointer.
class SampledImage {
  SampledImage(this.width, this.height, this.rgba);

  final int width;
  final int height;

  /// Straight-alpha RGBA, 8 bits per channel, rows top to bottom.
  final Uint8List rgba;

  /// The color at pixel ([x], [y]). Coordinates outside the image are clamped to the edge.
  Color colorAt(int x, int y) {
    final cx = x.clamp(0, width - 1);
    final cy = y.clamp(0, height - 1);
    final at = (cy * width + cx) * 4;
    return Color.fromARGB(rgba[at + 3], rgba[at], rgba[at + 1], rgba[at + 2]);
  }
}

/// The engine's hex form of [color]: `#rrggbbaa`.
String hexOf(Color color) {
  String two(double channel) =>
      (channel * 255).round().clamp(0, 255).toRadixString(16).padLeft(2, '0');
  return '#${two(color.r)}${two(color.g)}${two(color.b)}${two(color.a)}';
}

/// Parse `#rgb`, `#rrggbb` or `#rrggbbaa`. Anything else gives null.
Color? colorFromHex(String? text) {
  if (text == null) {
    return null;
  }
  var hex = text.trim();
  if (hex.startsWith('#')) {
    hex = hex.substring(1);
  }
  if (hex.length == 3) {
    hex = hex.split('').map((c) => '$c$c').join();
  }
  if (hex.length == 6) {
    hex = '${hex}ff';
  }
  if (hex.length != 8) {
    return null;
  }
  final value = int.tryParse(hex, radix: 16);
  if (value == null) {
    return null;
  }
  return Color.fromARGB(
    value & 0xff,
    (value >> 24) & 0xff,
    (value >> 16) & 0xff,
    (value >> 8) & 0xff,
  );
}

/// Decode the PNG previews the engine sends: non-interlaced, 8 or 16 bits per channel,
/// gray, gray with alpha, RGB or RGBA. Other PNGs give null.
///
/// This is done here rather than with the platform image decoder so the colors read are
/// exactly the stored values, with no color management, and so it runs synchronously.
SampledImage? decodePng(Uint8List bytes) {
  const signature = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];
  if (bytes.length < 8) {
    return null;
  }
  for (var i = 0; i < 8; i++) {
    if (bytes[i] != signature[i]) {
      return null;
    }
  }
  final view = ByteData.sublistView(bytes);
  var offset = 8;
  int? width, height, depth, colorType, interlace;
  final idat = BytesBuilder(copy: false);
  while (offset + 8 <= bytes.length) {
    final length = view.getUint32(offset);
    final type = String.fromCharCodes(bytes, offset + 4, offset + 8);
    final start = offset + 8;
    if (start + length > bytes.length) {
      return null;
    }
    if (type == 'IHDR') {
      width = view.getUint32(start);
      height = view.getUint32(start + 4);
      depth = bytes[start + 8];
      colorType = bytes[start + 9];
      interlace = bytes[start + 12];
    } else if (type == 'IDAT') {
      idat.add(Uint8List.sublistView(bytes, start, start + length));
    } else if (type == 'IEND') {
      break;
    }
    offset = start + length + 4;
  }
  if (width == null ||
      height == null ||
      width == 0 ||
      height == 0 ||
      interlace != 0 ||
      (depth != 8 && depth != 16)) {
    return null;
  }
  final channels = switch (colorType) {
    0 => 1,
    2 => 3,
    4 => 2,
    6 => 4,
    _ => 0,
  };
  if (channels == 0) {
    return null;
  }
  final List<int> raw;
  try {
    raw = ZLibDecoder().convert(idat.takeBytes());
  } on FormatException {
    return null;
  }
  final bytesPerPixel = channels * depth! ~/ 8;
  final stride = width * bytesPerPixel;
  if (raw.length < height * (stride + 1)) {
    return null;
  }
  // Undo the per-row filters.
  final pixels = Uint8List(height * stride);
  for (var y = 0; y < height; y++) {
    final filter = raw[y * (stride + 1)];
    final source = y * (stride + 1) + 1;
    final row = y * stride;
    for (var x = 0; x < stride; x++) {
      final value = raw[source + x];
      final left = x >= bytesPerPixel ? pixels[row + x - bytesPerPixel] : 0;
      final up = y > 0 ? pixels[row - stride + x] : 0;
      final upLeft = (x >= bytesPerPixel && y > 0)
          ? pixels[row - stride + x - bytesPerPixel]
          : 0;
      final int predicted = switch (filter) {
        0 => 0,
        1 => left,
        2 => up,
        3 => (left + up) >> 1,
        4 => _paeth(left, up, upLeft),
        _ => -1,
      };
      if (predicted < 0) {
        return null;
      }
      pixels[row + x] = (value + predicted) & 0xff;
    }
  }
  // Spread into RGBA8, keeping the high byte of 16-bit samples.
  final rgba = Uint8List(width * height * 4);
  final step = depth ~/ 8;
  for (var i = 0; i < width * height; i++) {
    int sample(int channel) => pixels[(i * channels + channel) * step];
    final at = i * 4;
    switch (channels) {
      case 1:
        rgba[at] = rgba[at + 1] = rgba[at + 2] = sample(0);
        rgba[at + 3] = 255;
      case 2:
        rgba[at] = rgba[at + 1] = rgba[at + 2] = sample(0);
        rgba[at + 3] = sample(1);
      case 3:
        rgba[at] = sample(0);
        rgba[at + 1] = sample(1);
        rgba[at + 2] = sample(2);
        rgba[at + 3] = 255;
      default:
        rgba[at] = sample(0);
        rgba[at + 1] = sample(1);
        rgba[at + 2] = sample(2);
        rgba[at + 3] = sample(3);
    }
  }
  return SampledImage(width, height, rgba);
}

int _paeth(int a, int b, int c) {
  final p = a + b - c;
  final pa = (p - a).abs();
  final pb = (p - b).abs();
  final pc = (p - c).abs();
  if (pa <= pb && pa <= pc) {
    return a;
  }
  return pb <= pc ? b : c;
}

/// Whether a parameter holds a color an eyedropper can fill in.
bool isColorParam(String operation, Map<String, dynamic> param) {
  if (param['kind'] == 'color') {
    return true;
  }
  // The color preset's value is text so it can also take a swatch name, but it is a color.
  return operation == 'color_preset' && param['key'] == 'color';
}

/// The picture shown while picking: the pointer becomes an eyedropper with a swatch of the
/// color under it, and a click picks that pixel.
class EyedropperView extends StatefulWidget {
  const EyedropperView({
    required this.png,
    required this.image,
    required this.onPicked,
    super.key,
  });

  final Uint8List png;
  final SampledImage image;
  final ValueChanged<Color> onPicked;

  @override
  State<EyedropperView> createState() => _EyedropperViewState();
}

class _EyedropperViewState extends State<EyedropperView> {
  Offset? _pointer;
  Color? _under;

  Color _sample(Offset local, double scale) => widget.image.colorAt(
    (local.dx / scale).floor(),
    (local.dy / scale).floor(),
  );

  @override
  Widget build(BuildContext context) {
    final image = widget.image;
    return LayoutBuilder(
      builder: (context, constraints) {
        // Fill the space, enlarging small images so single pixels are easy to hit.
        final scale = [
          constraints.maxWidth / image.width,
          constraints.maxHeight / image.height,
        ].reduce((a, b) => a < b ? a : b);
        final size = Size(image.width * scale, image.height * scale);
        return Center(
          child: SizedBox.fromSize(
            size: size,
            child: MouseRegion(
              key: const Key('eyedropper-surface'),
              cursor: SystemMouseCursors.none,
              onHover: (event) => setState(() {
                _pointer = event.localPosition;
                _under = _sample(event.localPosition, scale);
              }),
              onExit: (_) => setState(() => _pointer = null),
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTapUp: (details) =>
                    widget.onPicked(_sample(details.localPosition, scale)),
                child: Stack(
                  clipBehavior: Clip.none,
                  children: [
                    Positioned.fill(
                      child: Image.memory(
                        widget.png,
                        fit: BoxFit.fill,
                        filterQuality: FilterQuality.none,
                        gaplessPlayback: true,
                      ),
                    ),
                    if (_pointer != null) ..._cursor(_pointer!, _under),
                  ],
                ),
              ),
            ),
          ),
        );
      },
    );
  }

  /// An eyedropper whose tip sits on the pixel, and a swatch of the color under it.
  List<Widget> _cursor(Offset at, Color? under) {
    const icon = 22.0;
    return [
      Positioned(
        left: at.dx,
        top: at.dy - icon,
        child: IgnorePointer(
          child: Icon(
            Icons.colorize,
            size: icon,
            color: Colors.white,
            shadows: const [Shadow(blurRadius: 3)],
          ),
        ),
      ),
      if (under != null)
        Positioned(
          left: at.dx + icon,
          top: at.dy + 4,
          child: IgnorePointer(
            child: Container(
              key: const Key('eyedropper-swatch'),
              width: 28,
              height: 28,
              decoration: BoxDecoration(
                color: under,
                border: Border.all(color: Colors.white, width: 2),
                borderRadius: BorderRadius.circular(6),
                boxShadow: const [BoxShadow(blurRadius: 3)],
              ),
            ),
          ),
        ),
    ];
  }
}

/// A crosshair on the preview where a point setting lands, with the setting's name beside
/// it. A point outside the picture is drawn at the nearest edge, in the error color.
///
/// With [onMove] set it can be dragged. The callbacks use raw pointer events rather than a
/// gesture, so the preview's own pan and zoom cannot take the drag away from the marker.
/// Claims a drag that starts on [child] in the gesture arena, so the preview around it
/// never starts to pan. The pointer events themselves still reach the Listener above.
Widget claimDrag(Widget child) => GestureDetector(
  behavior: HitTestBehavior.opaque,
  onPanStart: (_) {},
  child: child,
);

class PointMarker extends StatelessWidget {
  const PointMarker({
    required this.label,
    required this.at,
    this.outside = false,
    this.dragging = false,
    this.onStart,
    this.onMove,
    this.onDone,
    super.key,
  });

  final String label;
  final Offset at;
  final bool outside;
  final bool dragging;

  /// The marker was grabbed, at this screen position.
  final ValueChanged<Offset>? onStart;

  /// The pointer's position on screen while the marker is held.
  final ValueChanged<Offset>? onMove;
  final VoidCallback? onDone;

  static const _size = 22.0;

  @override
  Widget build(BuildContext context) {
    final color = outside ? Theme.of(context).colorScheme.error : Colors.white;
    return Positioned(
      left: at.dx - _size / 2,
      top: at.dy - _size / 2,
      child: MouseRegion(
        cursor: onMove == null
            ? MouseCursor.defer
            : (dragging
                  ? SystemMouseCursors.grabbing
                  : SystemMouseCursors.grab),
        child: Listener(
          behavior: HitTestBehavior.opaque,
          onPointerDown: onMove == null
              ? null
              : (event) => onStart?.call(event.position),
          onPointerMove: onMove == null
              ? null
              : (event) => onMove!(event.position),
          onPointerUp: onMove == null ? null : (_) => onDone?.call(),
          onPointerCancel: onMove == null ? null : (_) => onDone?.call(),
          child: _claimIf(
            onMove != null,
            Row(
              key: Key('point-marker-$label'),
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                CustomPaint(
                  size: const Size.square(_size),
                  painter: _Crosshair(
                    dragging ? Theme.of(context).colorScheme.primary : color,
                  ),
                ),
                Container(
                  margin: const EdgeInsets.only(left: 2),
                  padding: const EdgeInsets.symmetric(
                    horizontal: 4,
                    vertical: 1,
                  ),
                  decoration: BoxDecoration(
                    color: Colors.black.withValues(alpha: 0.6),
                    borderRadius: BorderRadius.circular(4),
                  ),
                  child: Text(
                    outside ? '$label (outside)' : label,
                    style: TextStyle(color: color, fontSize: 10),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

Widget _claimIf(bool claim, Widget child) => claim ? claimDrag(child) : child;

class _Crosshair extends CustomPainter {
  const _Crosshair(this.color);

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final centre = size.center(Offset.zero);
    final dark = Paint()
      ..color = Colors.black.withValues(alpha: 0.7)
      ..strokeWidth = 3;
    final light = Paint()
      ..color = color
      ..strokeWidth = 1.5;
    for (final paint in [dark, light]) {
      canvas
        ..drawLine(
          Offset(centre.dx, 0),
          Offset(centre.dx, centre.dy - 3),
          paint,
        )
        ..drawLine(
          Offset(centre.dx, centre.dy + 3),
          Offset(centre.dx, size.height),
          paint,
        )
        ..drawLine(
          Offset(0, centre.dy),
          Offset(centre.dx - 3, centre.dy),
          paint,
        )
        ..drawLine(
          Offset(centre.dx + 3, centre.dy),
          Offset(size.width, centre.dy),
          paint,
        )
        ..drawCircle(centre, 5, paint..style = PaintingStyle.stroke);
      paint.style = PaintingStyle.fill;
    }
  }

  @override
  bool shouldRepaint(_Crosshair old) => old.color != color;
}

/// Which part of a box outline is held.
enum BoxHandle { move, topLeft, topRight, bottomLeft, bottomRight }

/// A box setting drawn over the preview: an outline that can be dragged to move it, with a
/// handle on each corner to resize it, and the setting's name at its top left.
///
/// Like [PointMarker] it uses raw pointer events, so the preview's pan and zoom cannot take
/// a drag away from it.
class BoxOutline extends StatelessWidget {
  const BoxOutline({
    required this.label,
    required this.rect,
    this.dragging = false,
    this.onStart,
    this.onMove,
    this.onDone,
    super.key,
  });

  final String label;

  /// The box on screen, in the coordinates of the stack it is placed in.
  final Rect rect;
  final bool dragging;
  final void Function(BoxHandle handle, Offset global)? onStart;
  final ValueChanged<Offset>? onMove;
  final VoidCallback? onDone;

  static const _handle = 12.0;

  Widget _grip(BoxHandle handle, MouseCursor cursor, {Widget? child}) {
    return MouseRegion(
      cursor: cursor,
      child: Listener(
        behavior: HitTestBehavior.opaque,
        onPointerDown: (event) => onStart?.call(handle, event.position),
        onPointerMove: (event) => onMove?.call(event.position),
        onPointerUp: (_) => onDone?.call(),
        onPointerCancel: (_) => onDone?.call(),
        child: claimDrag(child ?? const SizedBox.expand()),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final accent = Theme.of(context).colorScheme.primary;
    final line = dragging ? accent : Colors.white;
    const pad = _handle / 2;
    // On a small box the handles would cover the inside, so they move out past the corners
    // and the inside can still be grabbed to move it. The widget reaches a full handle past
    // the box on every side, so a handle out there can still be hit.
    final small = rect.width < 3 * _handle || rect.height < 3 * _handle;
    const reach = _handle;
    Widget corner(BoxHandle handle, MouseCursor cursor, double fx, double fy) {
      final push = small ? pad : 0.0;
      final cx = reach + fx * rect.width + (fx * 2 - 1) * push;
      final cy = reach + fy * rect.height + (fy * 2 - 1) * push;
      return Positioned(
        left: cx - pad,
        top: cy - pad,
        width: _handle,
        height: _handle,
        child: _grip(
          handle,
          cursor,
          child: Container(
            key: Key('box-$label-${handle.name}'),
            decoration: BoxDecoration(
              color: line,
              border: Border.all(color: Colors.black54),
              borderRadius: BorderRadius.circular(2),
            ),
          ),
        ),
      );
    }

    return Positioned(
      left: rect.left - reach,
      top: rect.top - reach,
      width: rect.width + 2 * reach,
      height: rect.height + 2 * reach,
      child: Stack(
        key: Key('box-outline-$label'),
        clipBehavior: Clip.none,
        children: [
          // The inside moves the box.
          Positioned(
            left: reach,
            top: reach,
            width: rect.width,
            height: rect.height,
            child: _grip(
              BoxHandle.move,
              dragging ? SystemMouseCursors.grabbing : SystemMouseCursors.move,
              child: DecoratedBox(
                key: Key('box-$label-move'),
                decoration: BoxDecoration(
                  border: Border.all(color: line, width: 1.5),
                  boxShadow: const [
                    BoxShadow(
                      color: Colors.black45,
                      blurRadius: 1,
                      spreadRadius: 0.5,
                    ),
                  ],
                ),
              ),
            ),
          ),
          Positioned(
            left: reach,
            top: reach - 16,
            child: IgnorePointer(
              child: Container(
                padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 1),
                decoration: BoxDecoration(
                  color: Colors.black.withValues(alpha: 0.6),
                  borderRadius: BorderRadius.circular(4),
                ),
                child: Text(label, style: TextStyle(color: line, fontSize: 10)),
              ),
            ),
          ),
          corner(
            BoxHandle.topLeft,
            SystemMouseCursors.resizeUpLeftDownRight,
            0,
            0,
          ),
          corner(
            BoxHandle.topRight,
            SystemMouseCursors.resizeUpRightDownLeft,
            1,
            0,
          ),
          corner(
            BoxHandle.bottomLeft,
            SystemMouseCursors.resizeUpRightDownLeft,
            0,
            1,
          ),
          corner(
            BoxHandle.bottomRight,
            SystemMouseCursors.resizeUpLeftDownRight,
            1,
            1,
          ),
        ],
      ),
    );
  }
}
