import 'package:material_ui/material_ui.dart';

/// How one operation group looks wherever it appears: the same icon and color in the stack
/// and in the catalog, so a line can be recognized at a glance.
///
/// The icons come from Material Icons, which ships with Flutter, so there is no extra
/// package or font to carry.
class CategoryStyle {
  const CategoryStyle(this.icon, this.color, this.label);

  final IconData icon;
  final Color color;
  final String label;
}

/// The groups the engine reports, in the order the catalog lists them.
const categoryOrder = <String>[
  'Geometry',
  'Values',
  'Selection',
  'Color and tone',
  'Filters',
  'Features',
  'Compositing',
  'Metadata',
  'Flow',
  'Output',
];

const _styles = <String, CategoryStyle>{
  'Geometry': CategoryStyle(Icons.crop_rotate, Color(0xFF3B82F6), 'Geometry'),
  'Values': CategoryStyle(Icons.data_object, Color(0xFF14B8A6), 'Values'),
  'Selection': CategoryStyle(
    Icons.highlight_alt,
    Color(0xFFF59E0B),
    'Selection',
  ),
  'Color and tone': CategoryStyle(
    Icons.palette_outlined,
    Color(0xFFEC4899),
    'Color and tone',
  ),
  'Filters': CategoryStyle(Icons.blur_on, Color(0xFF8B5CF6), 'Filters'),
  'Features': CategoryStyle(
    Icons.center_focus_strong,
    Color(0xFFEF4444),
    'Features',
  ),
  'Compositing': CategoryStyle(
    Icons.layers_outlined,
    Color(0xFF22C55E),
    'Compositing',
  ),
  'Metadata': CategoryStyle(Icons.sell_outlined, Color(0xFF64748B), 'Metadata'),
  'Flow': CategoryStyle(Icons.alt_route, Color(0xFFB45309), 'Flow'),
  'Output': CategoryStyle(Icons.save_alt, Color(0xFF0EA5E9), 'Output'),
};

const _unknown = CategoryStyle(Icons.help_outline, Color(0xFF9CA3AF), 'Other');

/// Operations that wear their own icon on the group's tinted square, so a line can be told
/// from its neighbours in the same group.
const _operationIcons = <String, IconData>{
  'restore_upscale': Icons.auto_fix_high,
};

/// The style for an engine category name. An unknown name gets a neutral icon.
CategoryStyle categoryStyle(String? category) => _styles[category] ?? _unknown;

/// A small tinted square holding a category icon.
class CategoryBadge extends StatelessWidget {
  const CategoryBadge({
    required this.category,
    this.operation,
    this.size = 22,
    super.key,
  });

  final String? category;

  /// The operation id, when it has an icon of its own.
  final String? operation;
  final double size;

  @override
  Widget build(BuildContext context) {
    final style = categoryStyle(category);
    return Tooltip(
      message: style.label,
      child: Container(
        key: Key('category-${style.label}'),
        width: size,
        height: size,
        decoration: BoxDecoration(
          color: style.color.withValues(alpha: 0.16),
          borderRadius: BorderRadius.circular(5),
        ),
        child: Icon(
          _operationIcons[operation] ?? style.icon,
          size: size * 0.64,
          color: style.color,
        ),
      ),
    );
  }
}
