import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

/// A small `( + | 100% | - )` zoom control for the preview. Clicking the percent opens a
/// popup just above the control, where a zoom can be typed or reset to 100%.
class ZoomControl extends StatefulWidget {
  const ZoomControl({
    required this.percent,
    required this.onZoomIn,
    required this.onZoomOut,
    required this.onSet,
    required this.onReset,
    this.canZoomIn = true,
    this.canZoomOut = true,
    super.key,
  });

  /// The zoom on show: 100 is one image pixel per screen point.
  final double percent;
  final VoidCallback onZoomIn;
  final VoidCallback onZoomOut;

  /// A zoom typed into the popup, in percent.
  final ValueChanged<double> onSet;

  /// Back to 100%, one image pixel per screen point.
  final VoidCallback onReset;
  final bool canZoomIn;
  final bool canZoomOut;

  @override
  State<ZoomControl> createState() => _ZoomControlState();
}

/// How a zoom is written: whole percents, or one decimal below 10%.
String formatZoom(double percent) =>
    percent >= 10 ? '${percent.round()}%' : '${percent.toStringAsFixed(1)}%';

/// A typed zoom such as `50`, `50%`, ` 12.5 ` or `12,5`. Null when it is not a positive
/// number.
double? parseZoom(String text) {
  final cleaned = text.trim().replaceAll('%', '').trim().replaceAll(',', '.');
  final value = double.tryParse(cleaned);
  return value != null && value.isFinite && value > 0 ? value : null;
}

class _ZoomControlState extends State<ZoomControl> {
  bool _editing = false;
  bool _invalid = false;
  final TextEditingController _text = TextEditingController();
  final FocusNode _field = FocusNode();

  @override
  void dispose() {
    _text.dispose();
    _field.dispose();
    super.dispose();
  }

  void _open() {
    setState(() {
      _editing = true;
      _invalid = false;
      _text.text = formatZoom(widget.percent).replaceAll('%', '');
    });
    _text.selection = TextSelection(
      baseOffset: 0,
      extentOffset: _text.text.length,
    );
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        _field.requestFocus();
      }
    });
  }

  void _close() {
    if (_editing) {
      setState(() => _editing = false);
    }
  }

  void _apply() {
    final value = parseZoom(_text.text);
    if (value == null) {
      setState(() => _invalid = true);
      return;
    }
    widget.onSet(value);
    _close();
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final surface = BoxDecoration(
      color: scheme.surfaceContainerHigh.withValues(alpha: 0.95),
      border: Border.all(color: scheme.outlineVariant),
      borderRadius: BorderRadius.circular(8),
    );
    Widget button(
      Key key,
      String tooltip,
      IconData icon,
      VoidCallback? onTap,
    ) => IconButton(
      key: key,
      tooltip: tooltip,
      visualDensity: VisualDensity.compact,
      iconSize: 18,
      constraints: const BoxConstraints.tightFor(width: 30, height: 30),
      padding: EdgeInsets.zero,
      onPressed: onTap,
      icon: Icon(icon),
    );
    final bar = DecoratedBox(
      key: const Key('zoom-control'),
      decoration: surface,
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          button(
            const Key('zoom-in'),
            'Zoom in',
            Icons.add,
            widget.canZoomIn ? widget.onZoomIn : null,
          ),
          InkWell(
            key: const Key('zoom-percent'),
            onTap: _editing ? _close : _open,
            borderRadius: BorderRadius.circular(4),
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 6),
              child: Text(
                formatZoom(widget.percent),
                style: Theme.of(context).textTheme.bodySmall?.copyWith(
                  fontFeatures: const [FontFeature.tabularFigures()],
                ),
              ),
            ),
          ),
          button(
            const Key('zoom-out'),
            'Zoom out',
            Icons.remove,
            widget.canZoomOut ? widget.onZoomOut : null,
          ),
        ],
      ),
    );
    final popup = DecoratedBox(
      key: const Key('zoom-popup'),
      decoration: surface,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(8, 6, 6, 6),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            SizedBox(
              width: 72,
              child: CallbackShortcuts(
                bindings: {
                  const SingleActivator(LogicalKeyboardKey.escape): _close,
                },
                child: TextField(
                  key: const Key('zoom-field'),
                  controller: _text,
                  focusNode: _field,
                  textAlign: TextAlign.end,
                  style: Theme.of(context).textTheme.bodySmall,
                  keyboardType: const TextInputType.numberWithOptions(
                    decimal: true,
                  ),
                  decoration: InputDecoration(
                    isDense: true,
                    suffixText: '%',
                    errorText: _invalid ? '' : null,
                    errorStyle: const TextStyle(height: 0, fontSize: 0),
                    contentPadding: const EdgeInsets.symmetric(
                      horizontal: 6,
                      vertical: 6,
                    ),
                  ),
                  onChanged: (_) {
                    if (_invalid) {
                      setState(() => _invalid = false);
                    }
                  },
                  // Keep the cursor after Enter, so a zoom that is not a number can be
                  // fixed, and Esc still closes the popup.
                  onEditingComplete: () {},
                  onSubmitted: (_) => _apply(),
                ),
              ),
            ),
            const SizedBox(width: 6),
            TextButton(
              key: const Key('zoom-reset'),
              style: TextButton.styleFrom(
                visualDensity: VisualDensity.compact,
                padding: const EdgeInsets.symmetric(horizontal: 8),
                minimumSize: const Size(0, 30),
              ),
              onPressed: () {
                widget.onReset();
                _close();
              },
              child: const Text('Reset'),
            ),
          ],
        ),
      ),
    );
    return TapRegion(
      onTapOutside: (_) => _close(),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.end,
        children: [
          if (_editing) ...[popup, const SizedBox(height: 4)],
          bar,
        ],
      ),
    );
  }
}
