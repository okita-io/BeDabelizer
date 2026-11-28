import 'package:material_ui/material_ui.dart';

void main() {
  runApp(const BeDabelizerApp());
}

/// Desktop shell. The stack, preview, and batch UI arrive in milestone M10.
class BeDabelizerApp extends StatelessWidget {
  const BeDabelizerApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'BeDabelizer',
      theme: ThemeData(colorScheme: .fromSeed(seedColor: Colors.blueGrey)),
      home: const Scaffold(body: Center(child: Text('BeDabelizer'))),
    );
  }
}
