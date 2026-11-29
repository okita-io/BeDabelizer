import 'package:bedabelizer/home.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test(
    'the origin of dropped images is the deepest folder that holds them all',
    () {
      expect(commonFolder(['/a/b/one.png']), '/a/b');
      expect(commonFolder(['/a/b/one.png', '/a/b/two.png']), '/a/b');
      expect(commonFolder(['/a/b/one.png', '/a/c/two.png']), '/a');
      expect(
        commonFolder(['/a/bc/one.png', '/a/b/two.png']),
        '/a',
        reason: 'whole folder names, not prefixes',
      );
      expect(commonFolder(['/x/one.png', '/y/two.png']), '/');
      expect(
        commonFolder([r'C:\photos\a.png', r'C:\photos\b.png']),
        r'C:\photos',
      );
    },
  );
}
