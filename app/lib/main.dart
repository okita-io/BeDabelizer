import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/home.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  runApp(BeDabelizerApp(engine: FfiEngine()));
}

/// Desktop shell: stack, preview, and batch.
class BeDabelizerApp extends StatelessWidget {
  const BeDabelizerApp({required this.engine, super.key});

  final Engine engine;

  @override
  Widget build(BuildContext context) {
    final scheme = ColorScheme.fromSeed(seedColor: Colors.blueGrey);
    final dark = ColorScheme.fromSeed(
      seedColor: Colors.blueGrey,
      brightness: Brightness.dark,
    );
    return MaterialApp(
      title: 'BeDabelizer',
      theme: ThemeData(colorScheme: scheme),
      darkTheme: ThemeData(colorScheme: dark),
      themeMode: ThemeMode.system,
      home: HomePage(engine: engine),
    );
  }
}
