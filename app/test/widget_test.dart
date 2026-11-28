import 'package:bedabelizer/main.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  testWidgets('shows the app title', (WidgetTester tester) async {
    await tester.pumpWidget(const BeDabelizerApp());

    expect(find.text('BeDabelizer'), findsOneWidget);
  });
}
