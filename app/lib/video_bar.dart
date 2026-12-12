import 'package:material_ui/material_ui.dart';

/// How long the user must stay on a frame before a stack with a slow (AI) operation
/// starts on it.
const videoSettleTime = Duration(milliseconds: 250);

/// The frame slider and counter shown under the preview while a video is open.
class VideoFrameBar extends StatelessWidget {
  const VideoFrameBar({
    required this.frame,
    required this.frames,
    required this.onScrub,
    required this.onCommit,
    super.key,
  });

  /// The frame the slider is on, starting at 0.
  final int frame;

  /// How many frames the video has. At least 1.
  final int frames;

  /// The slider moved, but the frame has not been loaded yet.
  final ValueChanged<int> onScrub;

  /// The user let go of the slider, or otherwise chose a frame to show.
  final ValueChanged<int> onCommit;

  @override
  Widget build(BuildContext context) {
    final total = frames < 1 ? 1 : frames;
    final shown = frame.clamp(0, total - 1);
    final label = 'Frame ${shown + 1} of $total';
    return Padding(
      padding: const EdgeInsets.fromLTRB(12, 0, 12, 8),
      child: Row(
        children: [
          SizedBox(
            width: 148,
            child: Text(label, key: const Key('frame-counter')),
          ),
          if (total > 1)
            Expanded(
              child: Semantics(
                label: label,
                slider: true,
                child: Slider(
                  key: const Key('frame-slider'),
                  min: 0,
                  max: (total - 1).toDouble(),
                  divisions: total - 1,
                  value: shown.toDouble(),
                  label: '${shown + 1}',
                  onChanged: (value) => onScrub(value.round()),
                  onChangeEnd: (value) => onCommit(value.round()),
                ),
              ),
            ),
        ],
      ),
    );
  }
}
