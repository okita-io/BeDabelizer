/// The line that tells what the AI model is doing: the stage text the engine reports and
/// the time since the model work began, for example `12 s · Running the model`. The time
/// comes first so it stays visible when a long stage text is cut.
///
/// [model] is the `model` value of the engine's `model_status` answer, or null when the
/// model is idle.
String? modelStatusLine(Object? model) {
  if (model is! Map<String, dynamic>) {
    return null;
  }
  final text = model['text'];
  if (text is! String || text.isEmpty) {
    return null;
  }
  final seconds = model['elapsed_secs'];
  if (seconds is! num) {
    return text;
  }
  return '${elapsedText(seconds.toInt())} · $text';
}

/// `42 s`, `1 min 05 s`.
String elapsedText(int seconds) {
  if (seconds < 60) {
    return '$seconds s';
  }
  final rest = (seconds % 60).toString().padLeft(2, '0');
  return '${seconds ~/ 60} min $rest s';
}
