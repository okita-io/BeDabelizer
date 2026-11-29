import 'package:bedabelizer/category_style.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('every group the engine reports has its own icon and color', () {
    final icons = <Object>{};
    final colors = <Object>{};
    for (final name in categoryOrder) {
      final style = categoryStyle(name);
      expect(style.label, name);
      icons.add(style.icon);
      colors.add(style.color);
    }
    expect(
      icons.length,
      categoryOrder.length,
      reason: 'no two groups share an icon',
    );
    expect(
      colors.length,
      categoryOrder.length,
      reason: 'no two groups share a color',
    );
  });

  test(
    'an unknown or missing group gets a neutral style instead of failing',
    () {
      expect(categoryStyle('Brand new group').label, 'Other');
      expect(categoryStyle(null).label, 'Other');
      expect(categoryStyle('Brand new group').icon, categoryStyle(null).icon);
    },
  );
}
