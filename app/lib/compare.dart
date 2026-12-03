import 'dart:typed_data';

import 'package:bedabelizer/preview_backdrop.dart';
import 'package:material_ui/material_ui.dart';

/// A before and after reveal. The picture before the selected line shows left of a
/// vertical line and the line's result shows right of it. Drag the line, or click the
/// picture, to move it.
///
/// Both pictures must be the same size; the window turns the reveal off for a line that
/// changes the picture's size.
class CompareView extends StatefulWidget {
  const CompareView({
    required this.before,
    required this.after,
    required this.split,
    required this.onSplit,
    this.onDragging,
    this.backdrop,
    super.key,
  });

  final Uint8List before;
  final Uint8List after;

  /// Solid fill behind transparent pixels, or null for the checkerboard.
  final Color? backdrop;

  /// Where the line is, from 0 (all after) to 1 (all before).
  final double split;
  final ValueChanged<double> onSplit;

  /// Called with true when the line is grabbed and false when it is let go, so the
  /// window can stop panning while the line moves.
  final ValueChanged<bool>? onDragging;

  /// How close to the line, in screen points, a press grabs it.
  static const grabDistance = 14.0;

  @override
  State<CompareView> createState() => _CompareViewState();
}

class _CompareViewState extends State<CompareView> {
  bool _dragging = false;
  Offset? _down;

  void _setDragging(bool on) {
    if (_dragging == on) {
      return;
    }
    setState(() => _dragging = on);
    widget.onDragging?.call(on);
  }

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, constraints) {
        final width = constraints.maxWidth;
        final lineX = widget.split.clamp(0.0, 1.0) * width;
        double fraction(Offset local) =>
            width <= 0 ? 0.5 : (local.dx / width).clamp(0.0, 1.0);
        return Listener(
          onPointerDown: (event) {
            _down = event.localPosition;
            if ((event.localPosition.dx - lineX).abs() <=
                CompareView.grabDistance) {
              _setDragging(true);
            }
          },
          onPointerMove: (event) {
            if (_dragging) {
              widget.onSplit(fraction(event.localPosition));
            }
          },
          onPointerUp: (event) {
            final down = _down;
            _down = null;
            if (_dragging) {
              _setDragging(false);
            } else if (down != null &&
                (event.localPosition - down).distance < 4) {
              // A click, not a pan: move the line there.
              widget.onSplit(fraction(event.localPosition));
            }
          },
          onPointerCancel: (_) {
            _down = null;
            _setDragging(false);
          },
          child: Stack(
            fit: StackFit.expand,
            children: [
              Positioned.fill(
                child: ClipRect(
                  child: widget.backdrop != null
                      ? ColoredBox(color: widget.backdrop!)
                      : const CheckerboardBackground(),
                ),
              ),
              Image.memory(
                widget.after,
                key: const Key('compare-after'),
                fit: BoxFit.fill,
                gaplessPlayback: true,
              ),
              ClipRect(
                clipper: _LeftOf(lineX),
                child: Image.memory(
                  widget.before,
                  key: const Key('compare-before'),
                  fit: BoxFit.fill,
                  gaplessPlayback: true,
                ),
              ),
              const Positioned(left: 6, top: 6, child: _Tag('Before')),
              const Positioned(right: 6, top: 6, child: _Tag('After')),
              Positioned(
                left: lineX - CompareView.grabDistance,
                top: 0,
                bottom: 0,
                width: 2 * CompareView.grabDistance,
                child: MouseRegion(
                  cursor: SystemMouseCursors.resizeLeftRight,
                  child: _Divider(
                    key: const Key('compare-line'),
                    active: _dragging,
                  ),
                ),
              ),
            ],
          ),
        );
      },
    );
  }
}

class _LeftOf extends CustomClipper<Rect> {
  _LeftOf(this.x);

  final double x;

  @override
  Rect getClip(Size size) =>
      Rect.fromLTWH(0, 0, x.clamp(0.0, size.width), size.height);

  @override
  bool shouldReclip(_LeftOf old) => old.x != x;
}

/// The line with a round knob in the middle.
class _Divider extends StatelessWidget {
  const _Divider({required this.active, super.key});

  final bool active;

  @override
  Widget build(BuildContext context) {
    const shadow = [BoxShadow(color: Color(0x99000000), blurRadius: 3)];
    return Stack(
      alignment: Alignment.center,
      children: [
        Container(
          width: 2,
          decoration: const BoxDecoration(
            color: Colors.white,
            boxShadow: shadow,
          ),
        ),
        Container(
          width: 26,
          height: 26,
          decoration: BoxDecoration(
            color: active ? Colors.white : const Color(0xEEFFFFFF),
            shape: BoxShape.circle,
            boxShadow: shadow,
          ),
          child: const Icon(
            Icons.compare_arrows,
            size: 16,
            color: Colors.black87,
          ),
        ),
      ],
    );
  }
}

class _Tag extends StatelessWidget {
  const _Tag(this.text);

  final String text;

  @override
  Widget build(BuildContext context) {
    return IgnorePointer(
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
        decoration: BoxDecoration(
          color: const Color(0x99000000),
          borderRadius: BorderRadius.circular(4),
        ),
        child: Text(
          text,
          style: const TextStyle(color: Colors.white, fontSize: 11),
        ),
      ),
    );
  }
}
