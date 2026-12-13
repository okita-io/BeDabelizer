import 'dart:async';
import 'dart:math' as math;
import 'dart:convert';
import 'dart:io';

import 'package:bedabelizer/category_style.dart';
import 'package:bedabelizer/compare.dart';
import 'package:bedabelizer/engine.dart';
import 'package:bedabelizer/eyedropper.dart';
import 'package:bedabelizer/marks.dart';
import 'package:bedabelizer/model_status.dart';
import 'package:bedabelizer/preview_backdrop.dart';
import 'package:bedabelizer/settings_panel.dart';
import 'package:bedabelizer/video_bar.dart';
import 'package:bedabelizer/zoom_control.dart';
import 'package:desktop_drop/desktop_drop.dart';
import 'package:file_selector/file_selector.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:pasteboard/pasteboard.dart';

/// The working window: a stack, a preview, and a batch bar.
class HomePage extends StatefulWidget {
  const HomePage({required this.engine, super.key});

  final Engine engine;

  @override
  State<HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<HomePage> {
  Map<String, dynamic> _state = {'lines': <dynamic>[], 'alerts': <dynamic>[]};
  List<Map<String, dynamic>> _catalog = [];
  Uint8List? _preview;
  // Shown size and the size of the picture at the shown line, in that line's pixels.
  Size? _previewSize;
  Size? _lineSize;

  /// What the shown line found (points, lines, boxes), drawn over the picture.
  PreviewMarks _marks = PreviewMarks.empty;
  // A point marker being dragged: the setting's key and where it is now, in line pixels.
  (String, Offset)? _markerDrag;
  // How far from the marker's centre it was grabbed, so it does not jump to the pointer.
  Offset _markerGrab = Offset.zero;
  // A box outline being dragged.
  _BoxDrag? _boxDrag;
  // The preview on show is the picture before the selected line (so a crop box can be seen
  // over what it cuts), not the line's result.
  bool _previewIsInput = false;
  // The user asked to see the selected line's result instead of its box.
  bool _showResult = false;
  // Tint the shown line's selection red, and whether the shown line has one.
  bool _showSelection = true;
  bool _hasSelection = false;
  // Before and after reveal: the picture before the selected line, left of a line the
  // user slides, over the line's result.
  bool _compare = false;
  Uint8List? _before;
  Uint8List? _after;
  // Which pictures the reveal compares: a line's result by its index, or -1 for the
  // original image on the before side. The after side defaults to the last line.
  int _beforeLine = -1;
  int? _afterLine;
  double _split = 0.5;
  bool _splitDragging = false;
  // Why the reveal cannot be shown for the selected line, when it cannot.
  String? _compareNote;
  final GlobalKey _pictureKey = GlobalKey(debugLabel: 'picture');
  // Zoom and pan of the preview. Put back to fit after a dialog closes, so a stray drag or
  // scroll can never leave the picture off the window.
  final TransformationController _view = TransformationController();
  String? _previewLabel;

  /// Set while the picture shown is a proxy and an AI restoration line is in the stack: the
  /// proxy shows a plain resize and the real result comes when edits settle.
  String? _restoreNote;
  String? _banner;
  String? _input;
  String? _openingPath;
  // Browsing an opened folder: its images in batch order, and the one on show.
  List<String> _folderImages = [];
  int _folderIndex = -1;
  // True when the images being browsed were dropped as a set. They are then what a run
  // processes, and with no output folder each result is saved beside its original.
  bool _pickedList = false;
  // A video is open: the engine's image is one frame of it, and the slider chooses which.
  String? _videoPath;
  int _videoFrame = 0;
  int _videoFrames = 0;
  // The frame under the pointer while the slider is dragged, before that frame is loaded.
  int? _videoScrub;
  final FocusNode _focus = FocusNode(debugLabel: 'window');
  bool _dragging = false;
  // Set while the user picks a color from the preview for an options dialog.
  _Picking? _picking;
  // True while a drag hovers over the Input path field. A drop there sets the input folder.
  bool _overInput = false;
  // The same for the Output path field. A drop there sets the output folder.
  bool _overOutput = false;
  final GlobalKey _inputFieldKey = GlobalKey(debugLabel: 'input-field');
  final GlobalKey _outputFieldKey = GlobalKey(debugLabel: 'output-field');
  String? _output;
  bool _recursive = false;
  bool _dryRun = false;
  bool _busy = false;
  double _stackFraction = 0.34;
  bool _batchRunning = false;
  bool _agentControl = false;
  String? _controlSocket;

  /// What the Settings dialog shows for agent control; follows `_agentControl`.
  final ValueNotifier<({bool on, String? socket})> _agentState = ValueNotifier((
    on: false,
    socket: null,
  ));
  int _rev = 0;

  /// Operation ids added this session, newest first, for the top of the Add dialog.
  final List<String> _recentOperations = [];

  /// Bumped whenever the document's image is (re)opened, so the Image path field shows the
  /// loaded path again even when a typed edit left it different from an unchanged document.
  int _imageRevision = 0;
  String? _batchProgress;
  Timer? _progressTimer;

  /// What the AI model is doing (stage and time), shown while the window is busy. Polled
  /// without the session lock, so it also answers while a load holds the model.
  String? _modelLine;
  Timer? _modelTimer;

  @override
  void initState() {
    super.initState();
    _refresh();
    _modelTimer = Timer.periodic(
      const Duration(milliseconds: 500),
      (_) => unawaited(_pollModel()),
    );
    if (Platform.environment['BEDABELIZER_CONTROL'] == '1') {
      unawaited(_setAgentControl(true));
    }
  }

  List<Map<String, dynamic>> get _lines => _maps(_state['lines']);

  List<Map<String, dynamic>> get _alerts => _maps(_state['alerts']);

  /// When set, fills transparent preview pixels with this color. Otherwise a checkerboard.
  /// The backdrop is always opaque: a color with transparency cannot flatten a picture.
  Color? get _alphaBackdrop =>
      colorFromHex(_state['alpha_backdrop'] as String?)?.withValues(alpha: 1);

  int? get _selection => (_state['selection'] as num?)?.toInt();

  /// The open file is a video and ffmpeg is not installed.
  bool get _ffmpegWarning =>
      _banner != null &&
      _banner!.contains('ffmpeg is required to read a video file');

  /// Settings and component downloads. A download can add operations to the catalog and
  /// clear alerts, so the catalog and preview are read again afterwards.
  Future<void> _openSettings() async {
    _resetView();
    await showDialog<void>(
      context: context,
      builder: (context) => SettingsDialog(
        engine: widget.engine,
        agentControl: _agentState,
        onAgentControl: _setAgentControl,
      ),
    );
    _resetView();
    if (mounted) {
      await _refresh();
    }
  }

  Future<void> _refresh() async {
    final catalog = await _call({'op': 'catalog'});
    if (catalog != null) {
      setState(() => _catalog = _maps(catalog['catalog']));
    }
    await _call({'op': 'state'});
    await _loadPreview();
  }

  Future<Map<String, dynamic>?> _call(Map<String, dynamic> request) async {
    try {
      final response = await widget.engine.call(request);
      if (!mounted) {
        return response;
      }
      if (request['op'] == 'open_image' && response['ok'] == true) {
        _imageRevision++;
      }
      if (response['ok'] != true) {
        // A preview the engine cancelled because a newer request or an edit replaced it.
        if (response['code'] == 'E_CANCELLED') {
          return null;
        }
        setState(
          () => _banner =
              response['message'] as String? ?? 'The engine call failed.',
        );
        return null;
      }
      final rev = response['rev'];
      if (rev is num && rev.toInt() > _rev) {
        _rev = rev.toInt();
      }
      setState(() {
        _banner = null;
        final state = response['state'];
        if (state is Map<String, dynamic>) {
          _state = state;
        }
      });
      return response;
    } catch (err) {
      if (mounted) {
        setState(() => _banner = err.toString());
      }
      return null;
    }
  }

  /// Newest preview request. A reply for an older one is dropped.
  int _previewSeq = 0;

  /// Show a quick proxy render now. The full-resolution render follows once edits settle.
  Future<void> _loadPreview() async {
    final seq = ++_previewSeq;
    final input = _wantsInputView();
    final response = await _call(_previewRequest('proxy'));
    await _finishPreview(seq, response, input: input);
  }

  /// A line that moves pixels around (a crop, a perspective) has boxes and points that
  /// refer to the picture before it. To show those, the preview shows that picture instead
  /// of the line's result, until the user asks for the result.
  bool _wantsInputView() {
    if (_showResult) {
      return false;
    }
    final index = _selection;
    if (index == null || index >= _lines.length) {
      return false;
    }
    final line = _lines[index];
    final spec = _spec(line['fn'] as String? ?? '');
    if (spec == null ||
        spec['changes_geometry'] != true ||
        line['enabled'] == false) {
      return false;
    }
    return _maps(spec['params'])
        .any((param) => param['kind'] == 'point' || param['kind'] == 'rect');
  }

  Map<String, dynamic> _previewRequest(String quality) {
    final index = _selection;
    return {
      'op': 'preview',
      'quality': quality,
      'show_selection': _showSelection,
      if (_wantsInputView() && index != null)
        'through': index > 0 ? index - 1 : 'source',
    };
  }

  Future<void> _finishPreview(
    int seq,
    Map<String, dynamic>? response, {
    bool input = false,
  }) async {
    if (seq != _previewSeq || !mounted || response == null) {
      // Cancelled, replaced by a newer request, or failed with a banner already shown.
      return;
    }
    final preview = response['preview'];
    if (preview is! Map<String, dynamic>) {
      setState(() {
        _preview = null;
        _previewLabel = null;
      });
      return;
    }
    _applyPreview(preview, input: input);
    await _loadBefore(seq, preview['proxy'] == true ? 'proxy' : 'full');
    if (preview['proxy'] == true || input != _wantsInputView()) {
      unawaited(_settleFull(seq));
    }
  }

  /// Whether the reveal applies now: it is on, a line is selected, and the preview shows
  /// that line's result rather than the picture before it.
  bool get _compareWanted =>
      _compare &&
      !_previewIsInput &&
      _selection != null &&
      _selection! < _lines.length;

  /// The stack line the before side shows the result of, or null for the original image.
  int? get _beforeIndex {
    final line = _beforeLine;
    return line >= 0 && line < _lines.length ? line : null;
  }

  /// The stack line the after side shows the result of. Last when none is chosen.
  int get _afterIndex {
    final line = _afterLine;
    return line != null && line >= 0 && line < _lines.length
        ? line
        : _lines.length - 1;
  }

  /// Fetch the two pictures of the reveal at the same quality as the preview on show, so
  /// they match pixel for pixel.
  Future<void> _loadBefore(int seq, String quality) async {
    if (!_compareWanted) {
      if (_before != null || _after != null || _compareNote != null) {
        setState(() {
          _before = null;
          _after = null;
          _compareNote = null;
        });
      }
      return;
    }
    Future<Map<String, dynamic>?> fetch(Object through) async {
      final response = await _call({
        'op': 'preview',
        'quality': quality,
        'through': through,
        // The reveal shows the pictures themselves, without a selection tint.
        'show_selection': false,
      });
      final preview = response?['preview'];
      return preview is Map<String, dynamic> && preview['png'] is String
          ? preview
          : null;
    }

    final before = await fetch(_beforeIndex ?? 'source');
    final after = await fetch(_afterIndex);
    if (seq != _previewSeq || !mounted) {
      return;
    }
    if (before == null || after == null) {
      setState(() {
        _before = null;
        _after = null;
      });
      return;
    }
    bool same(Map<String, dynamic> a, Map<String, dynamic> b) =>
        a['width'] == b['width'] &&
        a['height'] == b['height'] &&
        (a['line_width'] as num?)?.round() ==
            (b['line_width'] as num?)?.round() &&
        (a['line_height'] as num?)?.round() ==
            (b['line_height'] as num?)?.round();
    final shown = _previewSize;
    final fits =
        same(before, after) &&
        before['width'] == shown?.width.round() &&
        before['height'] == shown?.height.round();
    setState(() {
      _before = fits ? base64Decode(before['png'] as String) : null;
      _after = fits ? base64Decode(after['png'] as String) : null;
      _compareNote = fits ? null : "The two pictures and the selected line's picture are not the same size, so they cannot be laid over each other. Pick lines that keep the size.";
    });
  }

  /// Replace a proxy preview with the full-resolution one after a short pause. Any new
  /// request or edit in between cancels it.
  Future<void> _settleFull(int seq) async {
    await Future<void>.delayed(const Duration(milliseconds: 250));
    if (seq != _previewSeq || !mounted) {
      return;
    }
    final input = _wantsInputView();
    final response = await _call(_previewRequest('full'));
    if (seq != _previewSeq || !mounted) {
      return;
    }
    final preview = response?['preview'];
    if (preview is Map<String, dynamic>) {
      _applyPreview(preview, input: input);
      await _loadBefore(seq, 'full');
    }
  }

  Future<void> _mutate(Map<String, dynamic> request) async {
    // Any edit makes a preview that is still on its way stale.
    _previewSeq++;
    setState(() => _busy = true);
    final response = await _call(request);
    if (response != null && _state['image'] != null) {
      await _loadPreview();
    }
    if (mounted) {
      setState(() => _busy = false);
    }
  }

  void _resetView() => _view.value = Matrix4.identity();

  Future<void> _add() async {
    final id = await showDialog<String>(
      context: context,
      builder: (context) =>
          _CatalogDialog(catalog: _catalog, recent: _recentOperations),
    );
    _resetView();
    if (id != null) {
      // Most recent first, no repeats, a handful kept. Lasts until the app closes.
      _recentOperations
        ..remove(id)
        ..insert(0, id);
      if (_recentOperations.length > 5) {
        _recentOperations.removeLast();
      }
      await _mutate({'op': 'insert', 'fn': id});
    }
  }

  Future<void> _edit(
    Map<String, dynamic> line, {
    Map<String, dynamic>? values,
  }) async {
    final fn = line['fn'] as String? ?? '';
    final spec = _spec(fn);
    if (spec == null) {
      return;
    }
    final result = await showDialog<Object>(
      context: context,
      builder: (context) => _OptionsDialog(
        spec: spec,
        params:
            values ?? Map<String, dynamic>.from(line['params'] as Map? ?? {}),
        canPick: _state['image'] != null,
        colorFrom: _setColorSource(line),
      ),
    );
    _resetView();
    if (result is _PickColor) {
      await _startPicking(line, result);
    } else if (result is Map<String, dynamic>) {
      await _mutate({'op': 'params', 'id': line['id'], 'params': result});
    }
  }

  /// Where the color this line gets from above comes from, like "line 2 (Color preset)", or
  /// null when no line above sets one for it.
  String? _setColorSource(Map<String, dynamic> line) {
    final fed = line['fed_by'];
    final id = fed is Map ? fed['color'] : null;
    if (id is! String) {
      return null;
    }
    final index = _lines.indexWhere((item) => item['id'] == id);
    if (index < 0) {
      return null;
    }
    return 'line ${index + 1} (${_name(_lines[index]['fn'] as String? ?? '')})';
  }

  /// Hide the options dialog and let the user click a color in the picture. The picture
  /// shown is the image as it reaches this line, before the line itself runs, which is the
  /// one a color for this line should come from.
  Future<void> _startPicking(Map<String, dynamic> line, _PickColor pick) async {
    final index = _lines.indexWhere((item) => item['id'] == line['id']);
    _previewSeq++;
    final reply = await _call({
      'op': 'preview',
      'quality': 'proxy',
      'through': index > 0 ? index - 1 : 'source',
      // The colors picked must be the picture's, not the selection tint.
      'show_selection': false,
    });
    final png = reply?['preview']?['png'];
    final bytes = png is String ? base64Decode(png) : null;
    final image = bytes == null ? null : decodePng(bytes);
    if (!mounted) {
      return;
    }
    if (bytes == null || image == null) {
      setState(() => _banner = 'There is no picture to pick a color from.');
      await _edit(line, values: pick.values);
      return;
    }
    setState(() {
      _picking = _Picking(
        line: line,
        key: pick.key,
        values: pick.values,
        png: bytes,
        image: image,
        label: index > 0
            ? 'the image before ${_name(line['fn'] as String? ?? '')}'
            : 'the original image',
      );
    });
    _focus.requestFocus();
  }

  /// End picking. With a color, it goes into the options dialog, which opens again.
  Future<void> _finishPicking(Color? color) async {
    final picking = _picking;
    if (picking == null) {
      return;
    }
    setState(() => _picking = null);
    final values = Map<String, dynamic>.from(picking.values);
    if (color != null) {
      values[picking.key] = hexOf(color);
    }
    await _loadPreview();
    if (mounted) {
      await _edit(picking.line, values: values);
    }
  }

  Future<void> _openImagePath(String path, {bool fromFolder = false}) async {
    // The path field reports a change when a drop fills it in. That call arrives while
    // this one is still running, so the same path is not opened twice.
    if (!File(path).existsSync() || path == _openingPath) {
      return;
    }
    _openingPath = path;
    if (!fromFolder) {
      // An image picked by hand stays inside the folder being browsed when it is one of its
      // images. Any other image ends the browsing.
      final position = _folderImages.indexOf(path);
      if (position >= 0) {
        _folderIndex = position;
      } else {
        _folderImages = [];
        _folderIndex = -1;
        _pickedList = false;
      }
    }
    if (_looksLikeVideo(path)) {
      await _openVideo(path, 0);
      _openingPath = null;
      return;
    }
    setState(() {
      _clearVideo();
      _busy = true;
    });
    final seq = ++_previewSeq;
    final response = await _call({
      'op': 'open_image',
      'path': path,
      'quality': 'proxy',
    });
    await _finishPreview(seq, response);
    _openingPath = null;
    if (mounted) {
      setState(() => _busy = false);
    }
  }

  /// Video extensions opened as a frame sequence. The engine still checks the contents.
  static const _videoExtensions = {
    'mp4',
    'mov',
    'm4v',
    'mkv',
    'webm',
    'avi',
    'mpg',
    'mpeg',
    'wmv',
    'flv',
  };

  bool _looksLikeVideo(String path) {
    final dot = path.lastIndexOf('.');
    return dot >= 0 &&
        _videoExtensions.contains(path.substring(dot + 1).toLowerCase());
  }

  void _clearVideo() {
    _videoPath = null;
    _videoFrame = 0;
    _videoFrames = 0;
    _videoScrub = null;
    _settleTimer?.cancel();
    _stackShownFor = null;
  }

  /// Open [path] and show frame [frame] (0 is the first). The stack then edits that frame.
  Future<void> _openVideo(String path, int frame) async {
    _focus.requestFocus();
    setState(() {
      _videoPath = path;
      _videoScrub = null;
      _busy = true;
    });
    final seq = ++_previewSeq;
    final response = await _call({
      'op': 'video_frame',
      'path': path,
      'frame': frame,
      'quality': 'proxy',
    });
    await _finishPreview(seq, response);
    if (!mounted) {
      return;
    }
    final video = response?['video'];
    setState(() {
      _busy = false;
      if (video is Map) {
        _videoPath = video['path'] as String? ?? path;
        _videoFrame = (video['frame'] as num?)?.toInt() ?? frame;
        _videoFrames = (video['frames'] as num?)?.toInt() ?? 0;
        _stackShownFor = _videoFrame;
      } else {
        _clearVideo();
      }
    });
  }

  /// How long the user must stay on a frame before a stack with a slow (AI) operation
  /// starts on it. Showing the frame itself never waits for this.
  static const videoSettle = videoSettleTime;

  Timer? _settleTimer;
  int? _peekWanted;
  Completer<void>? _peeking;

  /// An enabled Restore / upscale line is in the stack.
  bool get _hasRestorationLine => _lines.any(
    (line) =>
        line['enabled'] != false &&
        _spec(line['fn'] as String? ?? '')?['backend'] == 'onnx_restore',
  );

  /// Says that the picture is a plain resize until the edits settle. The chip keeps its
  /// room while hidden, so the header does not shift when the full render arrives.
  Widget _restoreNoteChip() => Visibility(
    visible: _restoreNote != null,
    maintainSize: true,
    maintainState: true,
    maintainAnimation: true,
    child: Padding(
      padding: const EdgeInsets.only(right: 6),
      child: Tooltip(
        message: _restoreNote ?? '',
        child: Chip(
          key: _restoreNote != null ? const Key('restore-note') : null,
          visualDensity: VisualDensity.compact,
          avatar: const Icon(Icons.auto_fix_high, size: 16),
          label: const Text('Plain resize until settled'),
        ),
      ),
    ),
  );

  /// Running the stack on a frame takes long when an enabled line uses the AI model
  /// (backend ONNX or ONNX restoration, or Background to alpha with Protect subject).
  /// Such a stack waits for [videoSettle] after the last frame change. Any other stack
  /// renders at once.
  bool get _stackIsSlow {
    for (final line in _lines) {
      if (line['enabled'] == false) {
        continue;
      }
      final spec = _spec(line['fn'] as String? ?? '');
      final params = line['params'];
      if (spec?['backend'] == 'onnx' ||
          spec?['backend'] == 'onnx_restore' ||
          (params is Map && params['protect_subject'] == true)) {
        return true;
      }
    }
    return false;
  }

  /// The slider is moving over [frame]: show that raw frame now and drop any stack run
  /// for an older one. The stack does not run until the user lets go.
  void _scrubTo(int frame) {
    final path = _videoPath;
    if (path == null || _videoFrames < 1) {
      return;
    }
    final index = frame.clamp(0, _videoFrames - 1);
    _settleTimer?.cancel();
    _settleTimer = null;
    _stackShownFor = null;
    _processGen++;
    _previewSeq++;
    setState(() {
      _videoScrub = index;
      _busy = false;
    });
    unawaited(_peek(path, index));
  }

  /// Show the raw frame, keeping only the latest request. The engine also stops a stack
  /// run that is still going for an older frame.
  Future<void> _peek(String path, int frame) async {
    _peekWanted = frame;
    if (_peeking != null) {
      return;
    }
    final done = _peeking = Completer<void>();
    try {
      while (mounted && _peekWanted != null) {
        final next = _peekWanted!;
        _peekWanted = null;
        final response = await _call({
          'op': 'video_peek',
          'path': path,
          'frame': next,
        });
        // A newer frame was asked for meanwhile, or a stack result is already shown.
        if (!mounted || _peekWanted != null || _stackShownFor == next) {
          continue;
        }
        _applyPreview(response?['preview']);
      }
    } finally {
      _peeking = null;
      done.complete();
    }
  }

  /// The frame whose stack result is on screen, so a late raw frame never covers it.
  int? _stackShownFor;
  int _processGen = 0;

  /// Show frame [frame] of the open video (slider released, or an arrow key): the raw
  /// frame at once, then the stack on it once the frame has settled.
  Future<void> _showFrame(int frame) async {
    final path = _videoPath;
    final count = _videoFrames;
    if (path == null || count < 1) {
      return;
    }
    final index = frame.clamp(0, count - 1);
    if (index == _videoFrame &&
        _videoScrub == null &&
        _stackShownFor == index) {
      return;
    }
    _stackShownFor = null;
    _settleTimer?.cancel();
    _processGen++;
    _previewSeq++;
    setState(() {
      _videoFrame = index;
      _videoScrub = null;
      _busy = false;
    });
    unawaited(_peek(path, index));
    _settleTimer = Timer(
      _stackIsSlow ? videoSettle : Duration.zero,
      () => unawaited(_processFrame(path, index)),
    );
  }

  /// Run the stack on [frame]. The raw frame stays up while it runs.
  Future<void> _processFrame(String path, int index) async {
    final pending = _peeking;
    if (pending != null) {
      await pending.future;
    }
    if (!mounted || index != _videoFrame || _videoScrub != null) {
      return;
    }
    final gen = ++_processGen;
    final seq = ++_previewSeq;
    setState(() => _busy = true);
    try {
      final response = await _call({
        'op': 'video_frame',
        'path': path,
        'frame': index,
        'quality': 'proxy',
      });
      await _finishPreview(seq, response);
      if (mounted && seq == _previewSeq && response?['preview'] != null) {
        _stackShownFor = index;
      }
    } finally {
      if (mounted && gen == _processGen) {
        setState(() => _busy = false);
      }
    }
  }

  /// File extensions the window offers to preview. The engine still checks the contents.
  static const _imageExtensions = {
    'png',
    'jpg',
    'jpeg',
    'webp',
    'gif',
    'bmp',
    'tif',
    'tiff',
    'tga',
    'ico',
    'qoi',
    'exr',
    'hdr',
    'pnm',
    'ppm',
    'pgm',
  };

  bool _looksLikeImage(String path) {
    final dot = path.lastIndexOf('.');
    return dot >= 0 &&
        _imageExtensions.contains(path.substring(dot + 1).toLowerCase());
  }

  /// Open a folder for browsing. Its first image is previewed through the stack, and the
  /// left and right arrow keys step through the images in the order a batch would run them.
  Future<void> _openFolder(String folder) async {
    final reply = await _call({
      'op': 'list_images',
      'path': folder,
      'recursive': _recursive,
    });
    if (reply == null || !mounted) {
      return;
    }
    final images =
        (reply['images'] as List?)?.cast<String>() ?? const <String>[];
    setState(() => _input = folder);
    if (images.isEmpty) {
      setState(() {
        _folderImages = [];
        _folderIndex = -1;
        _pickedList = false;
        _banner = 'There are no images in $folder.';
      });
      return;
    }
    setState(() {
      _folderImages = images;
      _folderIndex = 0;
      _pickedList = false;
    });
    _focus.requestFocus();
    await _openImagePath(images.first, fromFolder: true);
  }

  /// Browse a set of dropped images. The arrow keys step through them, a run processes
  /// exactly these, and the input path shows the folder they came from.
  Future<void> _openImageList(List<String> images) async {
    setState(() {
      _folderImages = List.of(images);
      _folderIndex = 0;
      _pickedList = true;
      _input = commonFolder(images);
    });
    _focus.requestFocus();
    await _openImagePath(images.first, fromFolder: true);
  }

  void _clearPickedList() {
    setState(() {
      _pickedList = false;
      _folderImages = [];
      _folderIndex = -1;
    });
  }

  /// Show the folder's next (`1`) or previous (`-1`) image. The list is a ring: after the
  /// last image comes the first, and before the first comes the last.
  Future<void> _step(int delta) async {
    final count = _folderImages.length;
    if (count < 2) {
      return;
    }
    final next = (_folderIndex + delta) % count;
    setState(() => _folderIndex = next);
    await _openImagePath(_folderImages[next], fromFolder: true);
  }

  /// ⌘V on macOS and Ctrl+V elsewhere, when no text field has the cursor.
  /// A held key repeats, and those repeats are not further pastes.
  bool _isPaste(KeyEvent event) {
    if (event is! KeyDownEvent ||
        event is KeyRepeatEvent ||
        event.logicalKey != LogicalKeyboardKey.keyV) {
      return false;
    }
    final keyboard = HardwareKeyboard.instance;
    final command = Platform.isMacOS
        ? keyboard.isMetaPressed
        : keyboard.isControlPressed;
    if (!command || keyboard.isShiftPressed || keyboard.isAltPressed) {
      return false;
    }
    final typing = FocusManager.instance.primaryFocus?.context
        ?.findAncestorWidgetOfExactType<EditableText>();
    return typing == null;
  }

  /// Open what the clipboard holds: image files copied in the file manager, as if they
  /// were dropped, or a picture (a screenshot, an image copied from a browser), which is
  /// written to a temporary PNG and opened from there.
  Future<void> _paste() async {
    final files = await Pasteboard.files();
    final images = files.where(_looksLikeImage).toList();
    if (images.isNotEmpty) {
      await _handleDrop(images);
      return;
    }
    final videos = files.where(_looksLikeVideo).toList();
    if (videos.isNotEmpty) {
      await _openImagePath(videos.first);
      return;
    }
    final bytes = await Pasteboard.image;
    if (!mounted) {
      return;
    }
    if (bytes == null || bytes.isEmpty) {
      setState(() => _banner = 'The clipboard has no image to paste.');
      return;
    }
    final now = DateTime.now();
    String two(int v) => v.toString().padLeft(2, '0');
    final stamp =
        '${now.year}${two(now.month)}${two(now.day)}-${two(now.hour)}${two(now.minute)}${two(now.second)}-${now.millisecond.toString().padLeft(3, '0')}';
    // Windows hands over a bitmap; macOS and Linux hand over PNG.
    final extension = bytes.length > 1 && bytes[0] == 0x42 && bytes[1] == 0x4d
        ? 'bmp'
        : 'png';
    final folder = Directory('${Directory.systemTemp.path}/bedabelizer-paste')
      ..createSync(recursive: true);
    final file = File('${folder.path}/pasted-$stamp.$extension')
      ..writeAsBytesSync(bytes, flush: true);
    await _openImagePath(file.path);
  }

  /// Save the open image through the whole stack to a file the user picks. The format
  /// follows the file's extension. This is how a pasted image is kept after editing.
  /// With a video open, it saves the frame on screen.
  Future<void> _saveImage() async {
    final source = _state['image'] as String?;
    if (source == null) {
      return;
    }
    final video = _videoPath;
    final String suggested;
    if (video != null && _videoFrames > 0) {
      final videoName = video.split(RegExp(r'[\\/]')).last;
      final videoDot = videoName.lastIndexOf('.');
      final videoStem = videoDot > 0
          ? videoName.substring(0, videoDot)
          : videoName;
      final number = (_videoFrame + 1).toString().padLeft(4, '0');
      suggested = '$videoStem-frame-$number.png';
    } else {
      final name = source.split(RegExp(r'[\\/]')).last;
      final dot = name.lastIndexOf('.');
      final stem = dot > 0 ? name.substring(0, dot) : name;
      suggested = '$stem-edited.png';
    }
    final location = await getSaveLocation(
      suggestedName: suggested,
      acceptedTypeGroups: const [
        XTypeGroup(label: 'PNG', extensions: ['png']),
        XTypeGroup(label: 'JPEG', extensions: ['jpg', 'jpeg']),
        XTypeGroup(label: 'WebP', extensions: ['webp']),
        XTypeGroup(label: 'TIFF', extensions: ['tif', 'tiff']),
      ],
    );
    if (location == null || !mounted) {
      return;
    }
    var path = location.path;
    if (!path.contains(RegExp(r'\.[A-Za-z0-9]+$'))) {
      path = '$path.png';
    }
    setState(() => _busy = true);
    final reply = await _call({'op': 'export_image', 'path': path});
    if (!mounted) {
      return;
    }
    setState(() => _busy = false);
    if (reply == null) {
      return;
    }
    final skipped = (reply['skipped'] as List?)?.length ?? 0;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        key: const Key('saved-image'),
        content: Text(
          'Saved ${reply['width']}×${reply['height']} to $path'
          '${skipped > 0 ? '. $skipped line${skipped == 1 ? '' : 's'} with alerts were skipped.' : ''}',
        ),
      ),
    );
  }

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    if (_isPaste(event)) {
      if (!_busy) {
        unawaited(_paste());
      }
      return KeyEventResult.handled;
    }
    if (_picking != null &&
        event is KeyDownEvent &&
        event.logicalKey == LogicalKeyboardKey.escape) {
      unawaited(_finishPicking(null));
      return KeyEventResult.handled;
    }
    if (event is KeyUpEvent) {
      return KeyEventResult.ignored;
    }
    final key = event.logicalKey;
    if (key != LogicalKeyboardKey.arrowLeft &&
        key != LogicalKeyboardKey.arrowRight) {
      return KeyEventResult.ignored;
    }
    // Arrows belong to a text field that has the cursor, and to shortcuts with a modifier.
    final keyboard = HardwareKeyboard.instance;
    if (keyboard.isShiftPressed ||
        keyboard.isControlPressed ||
        keyboard.isMetaPressed ||
        keyboard.isAltPressed) {
      return KeyEventResult.ignored;
    }
    final typing = FocusManager.instance.primaryFocus?.context
        ?.findAncestorWidgetOfExactType<EditableText>();
    if (typing != null) {
      return KeyEventResult.ignored;
    }
    // A video uses the arrows to move one frame. A folder of stills uses them to
    // move one file.
    if (_videoPath != null && _videoFrames > 1) {
      unawaited(
        _showFrame(
          (_videoScrub ?? _videoFrame) +
              (key == LogicalKeyboardKey.arrowRight ? 1 : -1),
        ),
      );
      return KeyEventResult.handled;
    }
    if (_folderImages.length < 2) {
      return KeyEventResult.ignored;
    }
    unawaited(_step(key == LogicalKeyboardKey.arrowRight ? 1 : -1));
    return KeyEventResult.handled;
  }

  /// Whether a drag at [global] is over the field that [key] marks.
  bool _overField(GlobalKey key, Offset global) {
    final box = key.currentContext?.findRenderObject() as RenderBox?;
    if (box == null || !box.hasSize) {
      return false;
    }
    return box.paintBounds.contains(box.globalToLocal(global));
  }

  /// Whether a drag at [global] is over the Input path field.
  bool _overInputField(Offset global) => _overField(_inputFieldKey, global);

  /// Whether a drag at [global] is over the Output path field.
  bool _overOutputField(Offset global) => _overField(_outputFieldKey, global);

  /// Something dropped on the Output path field. A folder becomes the output folder. A
  /// file makes its own folder the output folder. Nothing is opened or previewed.
  void _dropOnOutput(List<String> paths) {
    if (paths.isEmpty) {
      return;
    }
    final first = paths.first;
    final folder = FileSystemEntity.isDirectorySync(first)
        ? first
        : File(first).parent.path;
    setState(() {
      _output = folder;
      _banner = null;
    });
  }

  /// Something dropped on the Input path field. A folder becomes the input folder. A file
  /// makes its own folder the input folder, and that file is the one shown first.
  Future<void> _dropOnInput(List<String> paths) async {
    if (paths.isEmpty) {
      return;
    }
    final first = paths.first;
    final isFolder = FileSystemEntity.isDirectorySync(first);
    final folder = isFolder ? first : File(first).parent.path;
    await _openFolder(folder);
    if (isFolder || !mounted) {
      return;
    }
    final resolved = File(first).resolveSymbolicLinksSync();
    final position = _folderImages.indexWhere(
      (image) => image == first || image == resolved,
    );
    if (position > 0) {
      setState(() => _folderIndex = position);
      await _openImagePath(_folderImages[position], fromFolder: true);
    }
  }

  /// Files or folders dropped on the window. The first image is previewed through the
  /// stack. A folder with no image beside it becomes the batch input folder.
  Future<void> _handleDrop(List<String> paths) async {
    if (paths.isEmpty) {
      return;
    }
    final images = paths.where(_looksLikeImage).toList();
    final videos = paths.where(_looksLikeVideo).toList();
    if (images.isEmpty && videos.isNotEmpty) {
      await _openImagePath(videos.first);
      return;
    }
    if (images.length > 1) {
      await _openImageList(images);
      return;
    }
    if (images.isNotEmpty) {
      await _openImagePath(images.first);
      return;
    }
    final folders = paths.where(FileSystemEntity.isDirectorySync).toList();
    if (folders.isNotEmpty) {
      await _openFolder(folders.first);
      return;
    }
    setState(
      () => _banner =
          'Drop an image or a video (PNG, JPEG, MP4, MOV, ...) to preview it.',
    );
  }

  Future<void> _openImage() async {
    final file = await openFile(
      acceptedTypeGroups: const [
        XTypeGroup(
          label: 'images',
          extensions: [
            'png',
            'jpg',
            'jpeg',
            'webp',
            'gif',
            'bmp',
            'tif',
            'tiff',
            'tga',
          ],
        ),
        XTypeGroup(
          label: 'videos',
          extensions: ['mp4', 'mov', 'm4v', 'mkv', 'webm', 'avi'],
        ),
      ],
    );
    if (file == null) {
      return;
    }
    await _openImagePath(file.path);
  }

  void _applyPreview(Object? preview, {bool input = false}) {
    if (preview is! Map<String, dynamic>) {
      return;
    }
    final png = preview['png'];
    if (png is! String || !mounted) {
      return;
    }
    setState(() {
      _preview = base64Decode(png);
      _previewIsInput = input;
      _restoreNote = preview['restore_note'] as String?;
      _hasSelection = preview['selection'] == true;
      _marks = PreviewMarks.fromJson(preview['marks']);
      final shown = Size(
        (preview['width'] as num? ?? 0).toDouble(),
        (preview['height'] as num? ?? 0).toDouble(),
      );
      _previewSize = shown;
      _lineSize = Size(
        (preview['line_width'] as num? ?? shown.width).toDouble(),
        (preview['line_height'] as num? ?? shown.height).toDouble(),
      );
      _previewLabel =
          '${preview['width']}×${preview['height']} from ${preview['source_width']}×${preview['source_height']}';
    });
  }

  Future<void> _openStack() async {
    final file = await openFile(
      acceptedTypeGroups: const [
        XTypeGroup(label: 'stack', extensions: ['bdstack', 'json']),
      ],
    );
    if (file == null) {
      return;
    }
    await _mutate({'op': 'load', 'path': file.path});
  }

  Future<void> _saveStack() async {
    final location = await getSaveLocation(
      suggestedName: 'stack.bdstack',
      acceptedTypeGroups: const [
        XTypeGroup(label: 'stack', extensions: ['bdstack']),
      ],
    );
    if (location == null) {
      return;
    }
    await _call({'op': 'save', 'path': location.path});
  }

  Future<void> _pickFolder(bool input) async {
    final path = await getDirectoryPath();
    if (path == null || !mounted) {
      return;
    }
    setState(() {
      if (!input) {
        _output = path;
      }
    });
    if (input) {
      await _openFolder(path);
    }
  }

  /// Switch the control socket on or off. While it is on, other programs (the command
  /// line, an agent) can edit this window's document, and the window follows their edits.
  Future<void> _setAgentControl(bool on) async {
    final response = await _call({'op': on ? 'control_start' : 'control_stop'});
    final control = response?['control'];
    if (!mounted || control is! Map<String, dynamic>) {
      return;
    }
    final running = control['running'] == true;
    setState(() {
      _agentControl = running;
      _controlSocket = control['socket'] as String?;
      _agentState.value = (on: _agentControl, socket: _controlSocket);
    });
    if (running) {
      unawaited(_watchChanges());
    }
  }

  /// Long-poll the engine for edits made from outside. Our own edits update `_rev` through
  /// the replies, so only changes made by someone else reach `_syncFromEngine`.
  Future<void> _watchChanges() async {
    while (mounted && _agentControl) {
      try {
        final reply = await widget.engine.call({
          'op': 'wait_change',
          'since': _rev,
          'timeout_ms': 20000,
        });
        final rev = (reply['rev'] as num?)?.toInt() ?? _rev;
        if (!mounted || !_agentControl) {
          return;
        }
        if (reply['changed'] == true && rev > _rev) {
          _rev = rev;
          await _syncFromEngine();
        }
      } catch (_) {
        await Future<void>.delayed(const Duration(seconds: 1));
      }
    }
  }

  Future<void> _syncFromEngine() async {
    _imageRevision++;
    await _call({'op': 'state'});
    await _loadPreview();
  }

  @override
  void dispose() {
    _agentControl = false;
    _agentState.dispose();
    _view.dispose();
    _focus.dispose();
    _progressTimer?.cancel();
    _settleTimer?.cancel();
    _modelTimer?.cancel();
    super.dispose();
  }

  /// Ask the engine how far the running batch is. The engine answers even while the
  /// batch holds a worker, so the window stays responsive.
  Future<void> _pollProgress() async {
    try {
      final response = await widget.engine.call({'op': 'batch_progress'});
      final batch = response['batch'];
      if (!mounted || !_batchRunning || batch is! Map<String, dynamic>) {
        return;
      }
      setState(
        () => _batchProgress = '${batch['done']} of ${batch['total']} files',
      );
    } catch (_) {
      // A missed poll only delays the counter.
    }
  }

  Future<void> _pollModel() async {
    if (!_busy) {
      if (_modelLine != null && mounted) {
        setState(() => _modelLine = null);
      }
      return;
    }
    try {
      final response = await widget.engine.call({'op': 'model_status'});
      final line = modelStatusLine(response['model']);
      if (mounted && _busy && line != _modelLine) {
        setState(() => _modelLine = line);
      }
    } catch (_) {
      // A missed poll only delays the line.
    }
  }

  Future<void> _cancelBatch() async {
    try {
      await widget.engine.call({'op': 'batch_cancel'});
    } catch (_) {
      // The run ends on its own if the cancel call is lost.
    }
  }

  Future<void> _run() async {
    final block = _runBlock();
    // A second press, or a key, while a run is going must not start another.
    if (block != null || _busy || _batchRunning) {
      return;
    }
    // A real run writes files. A dry run only reports, so it needs no question.
    if (!_dryRun && !await _confirmRun()) {
      return;
    }
    if (!mounted || _busy || _batchRunning) {
      return;
    }
    setState(() {
      _busy = true;
      _batchRunning = true;
      _batchProgress = 'Starting';
    });
    _progressTimer?.cancel();
    _progressTimer = Timer.periodic(
      const Duration(milliseconds: 200),
      (_) => _pollProgress(),
    );
    Map<String, dynamic>? response;
    try {
      response = await _call({
        'op': 'batch',
        if (_pickedList) 'files': _folderImages else 'input': _input,
        'output': ?_output,
        'recursive': _recursive,
        'dry_run': _dryRun,
      });
    } catch (error) {
      // Never leave the window stuck on "busy" when the call itself fails.
      if (mounted) {
        setState(() => _banner = 'The run failed: $error');
      }
    }
    _progressTimer?.cancel();
    _progressTimer = null;
    if (mounted) {
      setState(() {
        _busy = false;
        _batchRunning = false;
        _batchProgress = null;
      });
    }
    final report = response?['report'];
    if (report is String && mounted) {
      await showDialog<void>(
        context: context,
        builder: (context) => AlertDialog(
          title: const Text('Batch report'),
          content: SingleChildScrollView(child: Text(report)),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(context),
              child: const Text('Close'),
            ),
          ],
        ),
      );
    }
  }

  /// Ask before a run that writes files. Names how many images and where they go.
  Future<bool> _confirmRun() async {
    final count = _pickedList ? _folderImages.length : null;
    final what = count != null
        ? '$count dropped ${count == 1 ? 'image' : 'images'}'
        : 'the images in ${_input ?? 'the input folder'}'
              '${_recursive ? ' and its subfolders' : ''}';
    final where = _output != null
        ? 'The results are saved in $_output.'
        : 'Each result is saved beside its original.';
    final answer = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Run the stack?'),
        content: Text(
          'This processes $what and writes files. $where\n\n'
          'Tick Dry run first to see what would happen without writing anything.',
        ),
        actions: [
          TextButton(
            key: const Key('run-cancel'),
            onPressed: () => Navigator.pop(context, false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            key: const Key('run-confirm'),
            onPressed: () => Navigator.pop(context, true),
            child: const Text('Run'),
          ),
        ],
      ),
    );
    _resetView();
    return answer == true;
  }

  String? _runBlock() {
    if (_alerts.isNotEmpty) {
      return 'Fix the alerts before running.';
    }
    if (!_pickedList && _input == null) {
      // A single open image (a pasted one, say) needs no folder: its edits are kept with
      // Save image. Run is for processing a whole folder.
      return _state['image'] != null
          ? 'Run processes a folder: choose an input folder. To keep this image, add operations and use Save image.'
          : 'Choose an input folder.';
    }
    if (!_pickedList && _output == null) {
      return 'Choose an output folder.';
    }
    final hasSave = _lines.any(
      (line) => line['fn'] == 'save' && line['enabled'] != false,
    );
    if (!hasSave) {
      return 'Add a Save line.';
    }
    return null;
  }

  Map<String, dynamic>? _spec(String id) {
    for (final spec in _catalog) {
      if (spec['id'] == id) {
        return spec;
      }
    }
    return null;
  }

  String _name(String id) => _spec(id)?['name'] as String? ?? id;

  @override
  Widget build(BuildContext context) {
    final block = _runBlock();
    return Focus(
      focusNode: _focus,
      autofocus: true,
      onKeyEvent: _onKey,
      // A click anywhere that is not a text field gives the window the arrow keys back.
      child: Listener(
        onPointerDown: (_) => _focus.requestFocus(),
        child: Scaffold(
          appBar: AppBar(
            title: Semantics(header: true, child: const Text('BeDabelizer')),
            actions: [
              Semantics(
                container: true,
                label: 'Toolbar',
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    _toolbarButton(
                      Icons.image_outlined,
                      'Open image',
                      'Open an image to preview the stack on',
                      _busy ? null : _openImage,
                    ),
                    _toolbarButton(
                      Icons.folder_open,
                      'Open stack',
                      'Open a saved stack file',
                      _busy ? null : _openStack,
                    ),
                    _toolbarButton(
                      Icons.save_outlined,
                      'Save stack',
                      'Save the stack to a file',
                      _busy ? null : _saveStack,
                    ),
                    _toolbarButton(
                      Icons.note_add_outlined,
                      'New',
                      'Start a new, empty stack',
                      _busy ? null : () => _mutate({'op': 'new'}),
                    ),
                    const _ToolbarDivider(),
                    IconButton(
                      tooltip: 'Undo',
                      onPressed: _busy ? null : () => _mutate({'op': 'undo'}),
                      icon: const Icon(Icons.undo),
                    ),
                    IconButton(
                      tooltip: 'Redo',
                      onPressed: _busy ? null : () => _mutate({'op': 'redo'}),
                      icon: const Icon(Icons.redo),
                    ),
                    const _ToolbarDivider(),
                    IconButton(
                      key: const Key('paste-image'),
                      tooltip: Platform.isMacOS
                          ? 'Paste image from the clipboard (⌘V)'
                          : 'Paste image from the clipboard (Ctrl+V)',
                      onPressed: _busy ? null : _paste,
                      icon: const Icon(Icons.content_paste),
                    ),
                    IconButton(
                      key: const Key('settings'),
                      tooltip: 'Settings and downloads',
                      onPressed: _openSettings,
                      icon: const Icon(Icons.settings_outlined),
                    ),
                  ],
                ),
              ),
            ],
          ),
          body: DropTarget(
            key: const Key('drop-target'),
            onDragEntered: (details) => setState(() {
              _dragging = true;
              _overInput = _overInputField(details.globalPosition);
              _overOutput = _overOutputField(details.globalPosition);
            }),
            onDragUpdated: (details) {
              final input = _overInputField(details.globalPosition);
              final output = _overOutputField(details.globalPosition);
              if (input != _overInput || output != _overOutput) {
                setState(() {
                  _overInput = input;
                  _overOutput = output;
                });
              }
            },
            onDragExited: (_) => setState(() {
              _dragging = false;
              _overInput = false;
              _overOutput = false;
            }),
            onDragDone: (details) {
              final onInput = _overInputField(details.globalPosition);
              final onOutput = _overOutputField(details.globalPosition);
              setState(() {
                _dragging = false;
                _overInput = false;
                _overOutput = false;
              });
              final paths = [for (final file in details.files) file.path];
              if (onOutput) {
                _dropOnOutput(paths);
              } else {
                unawaited(onInput ? _dropOnInput(paths) : _handleDrop(paths));
              }
            },
            child: Stack(
              children: [
                Positioned.fill(
                  child: Column(
                    children: [
                      if (_banner != null)
                        MaterialBanner(
                          key: const Key('banner'),
                          backgroundColor: _ffmpegWarning
                              ? Theme.of(context).colorScheme.tertiaryContainer
                              : null,
                          leading: _ffmpegWarning
                              ? Icon(
                                  Icons.warning_amber_rounded,
                                  color: Theme.of(context)
                                      .colorScheme
                                      .onTertiaryContainer,
                                )
                              : null,
                          content: Text(_banner!),
                          actions: [
                            if (_ffmpegWarning)
                              TextButton(
                                key: const Key('banner-settings'),
                                onPressed: () {
                                  setState(() => _banner = null);
                                  unawaited(_openSettings());
                                },
                                child: const Text('Settings'),
                              ),
                            TextButton(
                              onPressed: () => setState(() => _banner = null),
                              child: const Text('Dismiss'),
                            ),
                          ],
                        ),
                      Expanded(
                        child: LayoutBuilder(
                          builder: (context, constraints) {
                            final stackWidth =
                                (constraints.maxWidth * _stackFraction).clamp(
                                  240.0,
                                  constraints.maxWidth - 280,
                                );
                            return Row(
                              children: [
                                SizedBox(
                                  key: const Key('stack-pane'),
                                  width: stackWidth,
                                  child: _stackPane(block),
                                ),
                                MouseRegion(
                                  cursor: SystemMouseCursors.resizeColumn,
                                  child: GestureDetector(
                                    behavior: HitTestBehavior.opaque,
                                    onHorizontalDragUpdate: (details) {
                                      setState(() {
                                        _stackFraction =
                                            ((_stackFraction *
                                                    constraints.maxWidth) +
                                                details.delta.dx) /
                                            constraints.maxWidth;
                                        _stackFraction = _stackFraction.clamp(
                                          0.18,
                                          0.6,
                                        );
                                      });
                                    },
                                    child: const SizedBox(
                                      width: 8,
                                      child: VerticalDivider(width: 8),
                                    ),
                                  ),
                                ),
                                Expanded(
                                  key: const Key('preview-pane'),
                                  child: _previewPane(),
                                ),
                              ],
                            );
                          },
                        ),
                      ),
                      const Divider(height: 1),
                      _batchBar(),
                    ],
                  ),
                ),
                if (_dragging)
                  Positioned.fill(
                    child: IgnorePointer(
                      child: Container(
                        key: const Key('drop-overlay'),
                        margin: const EdgeInsets.all(8),
                        decoration: BoxDecoration(
                          color: Theme.of(context).colorScheme.primary
                              .withValues(alpha: 0.12),
                          border: Border.all(
                            color: Theme.of(context).colorScheme.primary,
                            width: 2,
                          ),
                          borderRadius: BorderRadius.circular(12),
                        ),
                        alignment: Alignment.center,
                        child: Text(
                          _overOutput
                              ? 'Drop to save the processed images in this folder'
                              : _overInput
                              ? "Drop to use this file's folder as the input"
                              : 'Drop an image to see the stack applied to it',
                          key: const Key('drop-message'),
                          style: Theme.of(context).textTheme.titleMedium,
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  /// A labelled toolbar button: icon, text and a tooltip saying what it does.
  Widget _toolbarButton(
    IconData icon,
    String label,
    String tip,
    VoidCallback? onPressed,
  ) {
    // shortcut: icons drop out below 900 points so the labels still fit; upgrade to a
    // menu if the toolbar grows.
    final roomy = MediaQuery.sizeOf(context).width >= 900;
    return Tooltip(
      message: tip,
      child: roomy
          ? TextButton.icon(
              onPressed: onPressed,
              icon: Icon(icon, size: 18),
              label: Text(label),
            )
          : TextButton(onPressed: onPressed, child: Text(label)),
    );
  }

  Widget _stackPane(String? block) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(12, 4, 4, 4),
          child: Row(
            children: [
              Semantics(header: true, child: const Text('Stack')),
              const Spacer(),
              IconButton(
                key: const Key('add-operation'),
                tooltip: 'Add operation',
                onPressed: _busy ? null : _add,
                icon: const Icon(Icons.add),
              ),
              IconButton(
                key: const Key('remove-operation'),
                tooltip: 'Remove selected',
                onPressed: _busy ? null : () => _mutate({'op': 'remove'}),
                icon: const Icon(Icons.remove),
              ),
            ],
          ),
        ),
        Expanded(
          child: Semantics(
            container: true,
            label: 'Operation stack, ${_lines.length} operations',
            child: _lines.isEmpty
                ? Center(
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        const Text('Add an operation to start.'),
                        const SizedBox(height: 8),
                        FilledButton.tonalIcon(
                          key: const Key('empty-add-operation'),
                          onPressed: _busy ? null : _add,
                          icon: const Icon(Icons.add),
                          label: const Text('Add operation'),
                        ),
                      ],
                    ),
                  )
                : ListView.builder(
                    itemCount: _lines.length,
                    itemBuilder: (context, index) => _lineTile(index),
                  ),
          ),
        ),
        const Divider(height: 1),
        // Only a status line: the switch lives in Settings.
        Tooltip(
          message: _agentControl
              ? 'Agents can edit this window. Socket: ${_controlSocket ?? ''}. Turn off in Settings.'
              : 'Agent control is off. Turn it on in Settings.',
          child: InkWell(
            key: const Key('agent-status'),
            onTap: _openSettings,
            child: Padding(
              padding: const EdgeInsets.fromLTRB(12, 4, 12, 2),
              child: Row(
                children: [
                  Icon(
                    Icons.smart_toy_outlined,
                    size: 14,
                    color: _agentControl
                        ? Theme.of(context).colorScheme.primary
                        : Theme.of(context).colorScheme.onSurfaceVariant,
                  ),
                  const SizedBox(width: 6),
                  Text(
                    _agentControl
                        ? 'Agents can edit this window'
                        : 'Agent control off',
                    style: Theme.of(context).textTheme.bodySmall,
                  ),
                ],
              ),
            ),
          ),
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(4, 0, 8, 4),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              // Wraps onto a second line when the stack pane is narrow.
              Wrap(
                alignment: WrapAlignment.spaceBetween,
                crossAxisAlignment: WrapCrossAlignment.center,
                spacing: 8,
                runSpacing: 4,
                children: [
                  _barCheck(
                    key: const Key('dry-run'),
                    label: 'Dry run',
                    value: _dryRun,
                    onChanged: (value) => setState(() => _dryRun = value),
                  ),
                  Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      OutlinedButton(
                        key: const Key('save-image'),
                        style: OutlinedButton.styleFrom(
                          visualDensity: VisualDensity.compact,
                          tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                          padding: const EdgeInsets.symmetric(horizontal: 12),
                        ),
                        onPressed: _state['image'] != null && !_busy
                            ? _saveImage
                            : null,
                        child: Text(
                          _videoPath == null ? 'Save image' : 'Save frame',
                        ),
                      ),
                      const SizedBox(width: 8),
                      Tooltip(
                        // The reason Run is off, right on the button.
                        message: block ?? '',
                        child: FilledButton(
                          key: const Key('run-batch'),
                          style: FilledButton.styleFrom(
                            visualDensity: VisualDensity.compact,
                            tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                            padding: const EdgeInsets.symmetric(horizontal: 12),
                            disabledBackgroundColor: Theme.of(context)
                                .colorScheme
                                .onSurface
                                .withValues(alpha: 0.2),
                            disabledForegroundColor: Theme.of(context)
                                .colorScheme
                                .onSurface
                                .withValues(alpha: 0.7),
                          ),
                          onPressed: block == null && !_busy ? _run : null,
                          child: Text(_dryRun ? 'Dry run' : 'Run'),
                        ),
                      ),
                      if (_batchRunning) ...[
                        const SizedBox(width: 8),
                        OutlinedButton(
                          key: const Key('cancel-batch'),
                          onPressed: _cancelBatch,
                          child: const Text('Cancel'),
                        ),
                      ],
                    ],
                  ),
                ],
              ),
            ],
          ),
        ),
      ],
    );
  }

  /// One operation in the stack: a framed row with its group icon, name, a short summary of
  /// its settings, and the controls that act on it. Kept low so more lines fit on screen.
  Widget _lineTile(int index) {
    final line = _lines[index];
    final id = line['id'] as String? ?? '';
    final fn = line['fn'] as String? ?? '';
    final enabled = line['enabled'] != false;
    final alert = _alerts
        .where((item) => item['line_id'] == id)
        .map((item) => item['message'])
        .join('\n');
    final selected = _selection == index;
    final scheme = Theme.of(context).colorScheme;
    final text = Theme.of(context).textTheme;
    final dim = enabled ? 1.0 : 0.6;
    return Semantics(
      container: true,
      selected: selected,
      label:
          '${index + 1}. ${_name(fn)}, ${enabled ? 'on' : 'off'}'
          '${alert.isEmpty ? '' : ', problem: $alert'}',
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 6),
        child: Material(
          color: selected ? scheme.secondaryContainer : scheme.surface,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(8),
            side: BorderSide(
              color: alert.isNotEmpty
                  ? scheme.error
                  : selected
                  ? scheme.primary
                  : scheme.outlineVariant,
              width: selected || alert.isNotEmpty ? 1.5 : 1,
            ),
          ),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            onTap: () => _mutate({'op': 'select', 'index': index}),
            onLongPress: () => _edit(line),
            child: Padding(
              padding: const EdgeInsets.fromLTRB(2, 1, 2, 1),
              child: Row(
                children: [
                  SizedBox(
                    width: 28,
                    height: 28,
                    child: Checkbox(
                      semanticLabel: 'Enable ${_name(fn)}',
                      visualDensity: VisualDensity.compact,
                      materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
                      value: enabled,
                      onChanged: (value) => _mutate({
                        'op': 'enable',
                        'id': id,
                        'enabled': value ?? false,
                      }),
                    ),
                  ),
                  Opacity(
                    opacity: dim,
                    child: CategoryBadge(
                      category: _category(fn),
                      operation: fn,
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Listener(
                      // A second click on the name soon after the first opens the
                      // options. Watched on the raw pointer, so a single click still
                      // selects at once (an onDoubleTap would hold every click back
                      // until the double-click time runs out). The row's buttons and
                      // checkbox are outside it.
                      onPointerDown: (event) {
                        final last = _lastRowDown;
                        _lastRowDown = (id, event.timeStamp);
                        if (last != null &&
                            last.$1 == id &&
                            event.timeStamp - last.$2 <=
                                const Duration(milliseconds: 300)) {
                          _lastRowDown = null;
                          unawaited(_edit(line));
                        }
                      },
                      child: Opacity(
                        opacity: dim,
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Text(
                              _name(fn),
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: text.bodySmall?.copyWith(
                                fontSize: 12.5,
                                height: 1.15,
                                fontWeight: FontWeight.w600,
                              ),
                            ),
                            Row(
                              children: [
                                if (alert.isNotEmpty)
                                  Padding(
                                    padding: const EdgeInsets.only(right: 3),
                                    child: Icon(
                                      Icons.warning_amber_rounded,
                                      size: 12,
                                      color: scheme.error,
                                    ),
                                  ),
                                Expanded(
                                  // The row cuts a long summary short; hovering shows it whole.
                                  child: Tooltip(
                                    key: Key('summary-tip-$id'),
                                    message: alert.isEmpty
                                        ? _summary(line)
                                        : alert,
                                    waitDuration: const Duration(
                                      milliseconds: 400,
                                    ),
                                    child: Text(
                                      alert.isEmpty ? _summary(line) : alert,
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: text.bodySmall?.copyWith(
                                        fontSize: 10.5,
                                        height: 1.15,
                                        color: alert.isNotEmpty
                                            ? scheme.error
                                            : selected
                                            ? scheme.onSecondaryContainer
                                            : scheme.onSurfaceVariant,
                                      ),
                                    ),
                                  ),
                                ),
                              ],
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
                  _lineButton(
                    'Move up',
                    Icons.arrow_upward,
                    index == 0
                        ? null
                        : () => _mutate({
                            'op': 'move',
                            'from': index,
                            'to': index - 1,
                          }),
                  ),
                  _lineButton(
                    'Move down',
                    Icons.arrow_downward,
                    index == _lines.length - 1
                        ? null
                        : () => _mutate({
                            'op': 'move',
                            'from': index,
                            'to': index + 1,
                          }),
                  ),
                  _lineButton(
                    'Options',
                    Icons.edit_outlined,
                    () => _edit(line),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  /// The last pointer down on a stack row and when, to spot a double-click.
  (String, Duration)? _lastRowDown;

  /// A small icon button for a stack line.
  Widget _lineButton(String tooltip, IconData icon, VoidCallback? onPressed) {
    return IconButton(
      tooltip: tooltip,
      onPressed: onPressed,
      icon: Icon(icon, size: 18),
      iconSize: 18,
      padding: EdgeInsets.zero,
      // Standard density: compact would take 8 points off the 30-point hit area.
      constraints: const BoxConstraints.tightFor(width: 30, height: 30),
      style: IconButton.styleFrom(
        tapTargetSize: MaterialTapTargetSize.shrinkWrap,
        minimumSize: const Size(30, 30),
        padding: EdgeInsets.zero,
      ),
    );
  }

  /// The group an operation belongs to, from the catalog.
  String? _category(String id) => _spec(id)?['category'] as String?;

  /// A short, plain description of a line's settings for its row: each setting by its
  /// label, not its id, and where an input comes from by line. Ids stay for agents.
  String _summary(Map<String, dynamic> line) {
    final specParams = {
      for (final param in _maps(_spec(line['fn'] as String? ?? '')?['params']))
        param['key']: param,
    };
    String words(Object? text) => '$text'.replaceAll('_', ' ');
    // "Box" reads as "box" mid-sentence; "JPEG quality" keeps its capitals.
    String lower(String text) =>
        text.length > 1 && text[1] == text[1].toLowerCase()
        ? text[0].toLowerCase() + text.substring(1)
        : text;
    String shown(Object? key, Object? value) {
      final param = specParams[key];
      if (value is bool) {
        return value ? 'on' : 'off';
      }
      return param?['kind'] == 'enum' ? words(value) : '$value';
    }

    final params = line['params'];
    final settings = params is Map && params.isNotEmpty
        ? params.entries
              .map((entry) {
                final label = specParams[entry.key]?['label'] ?? entry.key;
                return '${lower(words(label))} ${shown(entry.key, entry.value)}';
              })
              .join(', ')
        : 'no settings';
    // Say where an input comes from, so a value from another line is never a surprise.
    final fed = line['fed_by'];
    if (fed is! Map || fed.isEmpty) {
      return settings;
    }
    final sources = [
      for (final entry in fed.entries)
        if (_lines.indexWhere((l) => l['id'] == entry.value) case final index)
          index < 0
              ? 'uses the ${words(entry.key)} from a missing line'
              : 'uses the ${words(entry.key)} from '
                    '${_name(_lines[index]['fn'] as String? ?? '')} (line ${index + 1})',
    ];
    return '${sources.join(', ')} · $settings';
  }

  bool _selectedLineMovesPixels() {
    final index = _selection;
    if (index == null || index >= _lines.length) {
      return false;
    }
    return _spec(_lines[index]['fn'] as String? ?? '')?['changes_geometry'] ==
        true;
  }

  Widget _previewTitle() {
    final title = [?_imageName(), _previewLabel!, _previewStage()].join(' · ');
    // One line: a long name is cut with an ellipsis and the tooltip shows all of it.
    return Tooltip(
      message: title,
      child: Text(
        title,
        key: const Key('preview-title'),
        maxLines: 1,
        softWrap: false,
        overflow: TextOverflow.ellipsis,
      ),
    );
  }

  /// Which picture the preview shows: the original, the output of the selected line, or
  /// the picture that reaches it.
  String _previewStage() {
    final index = _selection;
    if (index == null || index >= _lines.length) {
      return 'original image';
    }
    final name = _name(_lines[index]['fn'] as String? ?? '');
    return _previewIsInput
        ? 'before $name (input to line ${index + 1})'
        : 'output of line ${index + 1} ($name)';
  }

  /// The open image's file name, for the title above the preview.
  String? _imageName() {
    final video = _videoPath;
    if (video != null && video.isNotEmpty) {
      final name = video.split(RegExp(r'[\\/]')).last;
      if (_videoFrames > 0) {
        final shown = (_videoScrub ?? _videoFrame) + 1;
        return '$name · frame $shown of $_videoFrames';
      }
      return name;
    }
    final path = _state['image'] as String?;
    if (path == null || path.isEmpty) {
      return null;
    }
    final name = path.split(RegExp(r'[\\/]')).last;
    final inFolder = _folderIndex >= 0 && _folderIndex < _folderImages.length;
    return inFolder
        ? '$name (${_folderIndex + 1}/${_folderImages.length})'
        : name;
  }

  /// Points the selected line works with, as (key, label, point) in that line's pixels. A
  /// line that moves pixels around shows them only over the picture before it.
  List<(String, String, Offset)> _selectedPoints() => [
    for (final shape in _selectedShapes())
      if (shape.kind == 'point') (shape.key, shape.label, shape.rect.topLeft),
  ];

  /// Boxes the selected line works with, in that line's pixels.
  List<_Shape> _selectedBoxes() => [
    for (final shape in _selectedShapes())
      if (shape.kind == 'rect') shape,
  ];

  List<_Shape> _selectedShapes() {
    final index = _selection;
    final lineSize = _lineSize;
    if (index == null || index >= _lines.length || lineSize == null) {
      return const [];
    }
    final line = _lines[index];
    final spec = _spec(line['fn'] as String? ?? '');
    if (spec == null || line['enabled'] == false) {
      return const [];
    }
    if (spec['changes_geometry'] == true && !_previewIsInput) {
      return const [];
    }
    final params = line['params'] as Map? ?? const {};
    final shapes = <_Shape>[];
    for (final param in _maps(spec['params'])) {
      final kind = param['kind'];
      if (kind != 'point' && kind != 'rect') {
        continue;
      }
      final value = params[param['key']] ?? param['default'];
      final count = kind == 'rect' ? 4 : 2;
      if (value is! List ||
          value.length < count ||
          value.take(count).any((v) => v is! num)) {
        continue;
      }
      final numbers = [
        for (final v in value.take(count)) (v as num).toDouble(),
      ];
      // Pixel settings are in pixels. The others (Crop by percent) are percent of the picture.
      final percent = param['pixels'] != true;
      double x(double v) => percent ? v / 100 * lineSize.width : v;
      double y(double v) => percent ? v / 100 * lineSize.height : v;
      final rect = kind == 'rect'
          ? Rect.fromLTWH(
              x(numbers[0]),
              y(numbers[1]),
              x(numbers[2]),
              y(numbers[3]),
            )
          : Rect.fromLTWH(numbers[0], numbers[1], 0, 0);
      shapes.add(
        _Shape(
          key: param['key'] as String,
          label: param['label'] as String? ?? param['key'] as String,
          kind: kind as String,
          percent: percent,
          rect: rect,
        ),
      );
    }
    return shapes;
  }

  /// Where a marker is drawn on screen: the dragged position while it is being dragged,
  /// else the saved point. Always the centre of a pixel, pinned to the picture's edge.
  Offset _markerAt(String key, Offset saved, Size line, double toScreen) {
    final drag = _markerDrag;
    final point = drag != null && drag.$1 == key ? drag.$2 : saved;
    return Offset(
      (point.dx.clamp(0, line.width - 1) + 0.5) * toScreen,
      (point.dy.clamp(0, line.height - 1) + 0.5) * toScreen,
    );
  }

  bool _isOutside(Offset point, Size line) =>
      point.dx < 0 ||
      point.dy < 0 ||
      point.dx >= line.width ||
      point.dy >= line.height;

  /// Follow the pointer. [global] is the pointer's screen position, which is turned into
  /// the picture's own pixels, so zooming or panning the preview does not matter.
  void _dragMarker(String key, Offset global, Size line) {
    final box = _pictureKey.currentContext?.findRenderObject() as RenderBox?;
    if (box == null || !box.hasSize || box.size.width == 0) {
      return;
    }
    final local = box.globalToLocal(global - _markerGrab);
    final perPixel = box.size.width / line.width;
    final point = Offset(
      (local.dx / perPixel).floorToDouble().clamp(0, line.width - 1),
      (local.dy / perPixel).floorToDouble().clamp(0, line.height - 1),
    );
    setState(() => _markerDrag = (key, point));
  }

  void _grabMarker(
    String key,
    Offset saved,
    Offset global,
    Size line,
    double toScreen,
  ) {
    final box = _pictureKey.currentContext?.findRenderObject() as RenderBox?;
    final centre = box?.localToGlobal(_markerAt(key, saved, line, toScreen));
    setState(() {
      _markerGrab = centre == null ? Offset.zero : global - centre;
      _markerDrag = (key, saved);
    });
  }

  /// A box's place on screen, relative to the picture: the dragged one while it is held.
  Rect _boxOnScreen(_Shape box, double toScreen) {
    final drag = _boxDrag;
    final rect = drag != null && drag.key == box.key ? drag.current : box.rect;
    return Rect.fromLTWH(
      rect.left * toScreen,
      rect.top * toScreen,
      rect.width * toScreen,
      rect.height * toScreen,
    );
  }

  Offset? _pictureLocal(Offset global) {
    final box = _pictureKey.currentContext?.findRenderObject() as RenderBox?;
    if (box == null || !box.hasSize) {
      return null;
    }
    return box.globalToLocal(global);
  }

  void _grabBox(_Shape box, BoxHandle mode, Offset global) {
    final local = _pictureLocal(global);
    if (local == null) {
      return;
    }
    setState(() => _boxDrag = _BoxDrag(box, mode, box.rect, local, box.rect));
  }

  /// Move or resize the held box by how far the pointer has gone, in the picture's pixels.
  /// The box stays inside the picture and at least one pixel wide.
  void _dragBox(Offset global, Size line) {
    final drag = _boxDrag;
    final local = _pictureLocal(global);
    final picture =
        _pictureKey.currentContext?.findRenderObject() as RenderBox?;
    if (drag == null ||
        local == null ||
        picture == null ||
        picture.size.width == 0) {
      return;
    }
    final perPixel = picture.size.width / line.width;
    final delta = (local - drag.startLocal) / perPixel;
    final start = drag.start;
    var left = start.left,
        top = start.top,
        right = start.right,
        bottom = start.bottom;
    switch (drag.mode) {
      case BoxHandle.move:
        final dx = delta.dx.clamp(-start.left, line.width - start.right);
        final dy = delta.dy.clamp(-start.top, line.height - start.bottom);
        left += dx;
        right += dx;
        top += dy;
        bottom += dy;
      case BoxHandle.topLeft:
        left = (start.left + delta.dx).clamp(0, right - 1);
        top = (start.top + delta.dy).clamp(0, bottom - 1);
      case BoxHandle.topRight:
        right = (start.right + delta.dx).clamp(left + 1, line.width);
        top = (start.top + delta.dy).clamp(0, bottom - 1);
      case BoxHandle.bottomLeft:
        left = (start.left + delta.dx).clamp(0, right - 1);
        bottom = (start.bottom + delta.dy).clamp(top + 1, line.height);
      case BoxHandle.bottomRight:
        right = (start.right + delta.dx).clamp(left + 1, line.width);
        bottom = (start.bottom + delta.dy).clamp(top + 1, line.height);
    }
    // Whole pixels, like the dialog.
    final rect = Rect.fromLTRB(
      left.roundToDouble(),
      top.roundToDouble(),
      right.roundToDouble(),
      bottom.roundToDouble(),
    );
    setState(() => _boxDrag = drag.moved(rect));
  }

  /// Save the box on the line as one undoable edit.
  Future<void> _dropBox() async {
    final drag = _boxDrag;
    final index = _selection;
    final line = _lineSize;
    if (drag == null ||
        index == null ||
        index >= _lines.length ||
        line == null) {
      setState(() => _boxDrag = null);
      return;
    }
    if (drag.current == drag.start) {
      setState(() => _boxDrag = null);
      return;
    }
    final rect = drag.current;
    double x(double v) =>
        drag.shape.percent ? (v / line.width * 1000).round() / 10 : v;
    double y(double v) =>
        drag.shape.percent ? (v / line.height * 1000).round() / 10 : v;
    await _mutate({
      'op': 'params',
      'id': _lines[index]['id'],
      'merge': true,
      'params': {
        drag.shape.key: [
          x(rect.left),
          y(rect.top),
          x(rect.width),
          y(rect.height),
        ],
      },
    });
    if (mounted) {
      setState(() => _boxDrag = null);
    }
  }

  /// Save the dragged point on the line, which re-renders the preview.
  Future<void> _dropMarker(String key) async {
    final drag = _markerDrag;
    final index = _selection;
    if (drag == null ||
        drag.$1 != key ||
        index == null ||
        index >= _lines.length) {
      setState(() => _markerDrag = null);
      return;
    }
    final id = _lines[index]['id'];
    await _mutate({
      'op': 'params',
      'id': id,
      'merge': true,
      'params': {
        key: [drag.$2.dx, drag.$2.dy],
      },
    });
    if (mounted) {
      setState(() => _markerDrag = null);
    }
  }

  /// The Before and After pickers of the reveal. Lines are numbered as in the stack.
  List<Widget> _compareChoices() {
    String label(int index) =>
        '${index + 1} · ${_name(_lines[index]['fn'] as String? ?? '')}';
    Widget picker({
      required Key key,
      required String title,
      required int value,
      required List<DropdownMenuItem<int>> items,
      required ValueChanged<int> onChanged,
    }) {
      // Both pickers have the same width with their labels in a fixed column, so the
      // two values start at the same x.
      return Padding(
        padding: const EdgeInsets.only(right: 16),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            SizedBox(width: 52, child: Text(title)),
            SizedBox(
              width: 220,
              child: DropdownButton<int>(
                key: key,
                value: value,
                isDense: true,
                isExpanded: true,
                items: items,
                onChanged: (next) {
                  if (next != null) {
                    onChanged(next);
                  }
                },
              ),
            ),
          ],
        ),
      );
    }

    void changed() {
      setState(() => _split = 0.5);
      unawaited(_loadPreview());
    }

    return [
      picker(
        key: const Key('compare-before-line'),
        title: 'Before',
        value: _beforeIndex ?? -1,
        items: [
          const DropdownMenuItem(value: -1, child: Text('Original image')),
          for (var i = 0; i < _lines.length; i++)
            DropdownMenuItem(
              value: i,
              child: Text(
                'After line ${label(i)}',
                overflow: TextOverflow.ellipsis,
              ),
            ),
        ],
        onChanged: (next) {
          _beforeLine = next;
          changed();
        },
      ),
      picker(
        key: const Key('compare-after-line'),
        title: 'After',
        value: _afterLine == null ? -1 : _afterIndex,
        items: [
          DropdownMenuItem(
            value: -1,
            child: Text(
              _lines.isEmpty
                  ? 'Output of the last line'
                  : 'Output of line ${_afterIndexLabel()} (${_name(_lines[_afterIndex]['fn'] as String? ?? '')})',
              overflow: TextOverflow.ellipsis,
            ),
          ),
          for (var i = 0; i < _lines.length; i++)
            DropdownMenuItem(
              value: i,
              child: Text(
                'After line ${label(i)}',
                overflow: TextOverflow.ellipsis,
              ),
            ),
        ],
        onChanged: (next) {
          _afterLine = next < 0 ? null : next;
          changed();
        },
      ),
    ];
  }

  String _afterIndexLabel() => '${_afterIndex + 1}';

  bool get _comparing => _compareWanted && _before != null && _after != null;

  /// The picture itself: the line's result, or the before and after reveal.
  Widget _picture() {
    if (!_comparing) {
      return _onAlphaBackdrop(
        _alphaBackdrop,
        Image.memory(_preview!, fit: BoxFit.fill, gaplessPlayback: true),
      );
    }
    return CompareView(
      key: const Key('compare-view'),
      before: _before!,
      after: _after!,
      split: _split,
      backdrop: _alphaBackdrop,
      onSplit: (value) => setState(() => _split = value),
      onDragging: (on) => setState(() => _splitDragging = on),
    );
  }

  Future<void> _setAlphaBackdrop({required bool enabled, Color? color}) async {
    if (_busy) {
      return;
    }
    final next = enabled
        ? hexOf(color ?? _alphaBackdrop ?? const Color(0xFFFFFFFF))
        : null;
    setState(() => _busy = true);
    final reply = await _call({'op': 'set_alpha_backdrop', 'color': next});
    if (!mounted) {
      return;
    }
    setState(() => _busy = false);
    if (reply == null) {
      return;
    }
  }

  Widget _onAlphaBackdrop(Color? fill, Widget image) =>
      PreviewOnBackdrop(fill: fill, child: image);

  Future<void> _editAlphaBackdropColor(Color current) async {
    // Six digits: the color is always opaque.
    final controller = TextEditingController(
      text: hexOf(current).substring(0, 7),
    );
    final edited = await showDialog<String>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Backdrop color'),
        content: TextField(
          key: const Key('alpha-backdrop-hex'),
          decoration: const InputDecoration(
            labelText: 'Color',
            hintText: '#rrggbb',
            helperText: 'Opaque. Any transparency in the color is ignored.',
          ),
          controller: controller,
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context),
            child: const Text('Cancel'),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, controller.text),
            child: const Text('Apply'),
          ),
        ],
      ),
    );
    controller.dispose();
    final parsed = colorFromHex(edited);
    if (parsed == null || !mounted) {
      return;
    }
    await _setAlphaBackdrop(enabled: true, color: parsed);
  }

  Widget _alphaBackdropChip() {
    final enabled = _alphaBackdrop != null;
    final color = _alphaBackdrop ?? const Color(0xFFFFFFFF);
    return Padding(
      padding: const EdgeInsets.only(right: 6),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          FilterChip(
            key: const Key('alpha-backdrop'),
            visualDensity: VisualDensity.compact,
            // On reads as on: a check, the theme's accent fill and an accent outline.
            avatar: Icon(
              enabled ? Icons.check : Icons.layers_outlined,
              size: 16,
            ),
            showCheckmark: false,
            selectedColor: Theme.of(context).colorScheme.primaryContainer,
            side: enabled
                ? BorderSide(color: Theme.of(context).colorScheme.primary)
                : null,
            label: const Text('Fill alpha'),
            tooltip:
                'Solid color behind transparency; checkerboard when off. '
                'JPEG export uses this color when alpha is flattened.',
            selected: enabled,
            onSelected: (on) =>
                unawaited(_setAlphaBackdrop(enabled: on, color: color)),
          ),
          if (enabled)
            Text(
              'Backdrop',
              key: const Key('alpha-backdrop-label'),
              style: Theme.of(context).textTheme.bodySmall,
            ),
          if (enabled)
            IconButton(
              key: const Key('alpha-backdrop-color'),
              tooltip: 'Backdrop color',
              visualDensity: VisualDensity.compact,
              onPressed: () => unawaited(_editAlphaBackdropColor(color)),
              icon: Container(
                width: 20,
                height: 20,
                decoration: BoxDecoration(
                  color: color,
                  border: Border.all(
                    color: Theme.of(context).colorScheme.outline,
                  ),
                  borderRadius: BorderRadius.circular(4),
                ),
              ),
            ),
        ],
      ),
    );
  }

  /// The preview has nothing drawn over it, so it is just the picture.
  bool _plainPreview() {
    final shown = _previewSize;
    final line = _lineSize;
    final marks = _previewIsInput ? PreviewMarks.empty : _marks;
    return shown == null ||
        line == null ||
        shown.isEmpty ||
        line.isEmpty ||
        (_selectedPoints().isEmpty &&
            _selectedBoxes().isEmpty &&
            marks.isEmpty);
  }

  /// Space kept around the picture. A marker near the edge hangs over it, so the picture
  /// always leaves this much room. It is the same for every line, so selecting another
  /// line never changes the fit, and with it the zoom percentage.
  static const double previewMargin = 48;

  /// The longest side, in screen points, the picture can be zoomed out to.
  static const double smallestPreview = 64;

  /// How far the preview can zoom out: until the picture, as it is shown at fit, has its
  /// longest side at [smallestPreview] points. A picture already that small cannot zoom out.
  double _minZoom(BoxConstraints pane) {
    final shown = _previewSize;
    if (shown == null || shown.isEmpty) {
      return 1;
    }
    final longest =
        (shown.width > shown.height ? shown.width : shown.height) *
        _fitScale(pane);
    return (smallestPreview / longest).clamp(0.0, 1.0);
  }

  /// How much the preview picture is shrunk to fit the pane: its own size, or smaller to
  /// fit, with a margin around it when markers are drawn. The same fit the preview uses.
  double _fitScale(BoxConstraints pane) {
    final shown = _previewSize;
    if (shown == null || shown.isEmpty) {
      return 1;
    }
    const margin = previewMargin;
    return [
      1.0,
      (pane.maxWidth - 2 * margin) / shown.width,
      (pane.maxHeight - 2 * margin) / shown.height,
    ].reduce((a, b) => a < b ? a : b).clamp(0.01, 1.0);
  }

  /// The largest zoom of the view, relative to fit.
  static const double largestZoom = 16;

  /// The last size of the preview pane, for the zoom control.
  BoxConstraints? _pane;

  /// Screen points per image pixel at a view zoom of 1 (fitted). The image is the one at the
  /// shown line, not the preview, which can be a reduced copy.
  double? _pointsPerPixel() {
    final pane = _pane;
    final shown = _previewSize;
    if (pane == null || shown == null || shown.isEmpty) {
      return null;
    }
    final line = _lineSize;
    final pixels = line != null && !line.isEmpty ? line.width : shown.width;
    return shown.width * _fitScale(pane) / pixels;
  }

  /// The view's zoom relative to fit, read from its x axis. `getMaxScaleOnAxis` would
  /// report 1 when zoomed out, because the z axis is not scaled.
  double _viewScale() {
    final m = _view.value.storage;
    return math.sqrt(m[0] * m[0] + m[1] * m[1]);
  }

  /// The zoom on show, in percent of the image's own size.
  double _zoomPercent() => (_pointsPerPixel() ?? 1) * _viewScale() * 100;

  /// Zoom the view to [viewScale] (relative to fit) about the middle of the pane, kept
  /// within the zoom limits.
  void _zoomViewTo(double viewScale) {
    final pane = _pane;
    if (pane == null) {
      return;
    }
    final target = viewScale.clamp(_minZoom(pane), largestZoom);
    final current = _viewScale();
    if (current <= 0) {
      return;
    }
    final k = target / current;
    final cx = pane.maxWidth / 2;
    final cy = pane.maxHeight / 2;
    _view.value = Matrix4.translationValues(cx, cy, 0)
      ..multiply(Matrix4.diagonal3Values(k, k, k))
      ..multiply(Matrix4.translationValues(-cx, -cy, 0))
      ..multiply(_view.value);
  }

  /// Zoom to [percent] of the image's own size.
  void _zoomToPercent(double percent) {
    final perPixel = _pointsPerPixel();
    if (perPixel == null || perPixel <= 0) {
      return;
    }
    _zoomViewTo(percent / 100 / perPixel);
  }

  /// Show the picture at 100%, one image pixel per screen point, centred in the pane.
  void _zoomToActualSize() {
    _resetView();
    _zoomToPercent(100);
  }

  /// The zooms the + and - buttons step through, in percent.
  static const List<double> zoomSteps = [
    1, 2, 3, 5, 6.25, 8, 10, 12.5, 16, 20, 25, 33.3, 50, 66.7, 75, 100, //
    125, 150, 200, 300, 400, 600, 800, 1200, 1600, 2400, 3200,
  ];

  /// The next step above (or below) the zoom on show.
  void _stepZoom({required bool zoomIn}) {
    final now = _zoomPercent();
    final next = zoomIn
        ? zoomSteps.firstWhere((p) => p > now * 1.001, orElse: () => now * 2)
        : zoomSteps.lastWhere((p) => p < now * 0.999, orElse: () => now / 2);
    _zoomToPercent(next);
  }

  /// Thin position bars on the right and bottom edges while the picture is zoomed in, so
  /// it is clear how much lies outside the pane and where the view is.
  Widget _scrollIndicators(BoxConstraints pane) => IgnorePointer(
    child: ListenableBuilder(
      listenable: _view,
      builder: (context, _) {
        final m = _view.value.storage;
        final s = _viewScale();
        if (s <= 1.001 || pane.maxWidth <= 0 || pane.maxHeight <= 0) {
          return const SizedBox.shrink();
        }
        final color = Theme.of(context).colorScheme.onSurface
            .withValues(alpha: 0.6);
        double start(double translation, double extent) =>
            (-translation / s / extent).clamp(0.0, 1 - 1 / s);
        final x = start(m[12], pane.maxWidth);
        final y = start(m[13], pane.maxHeight);
        return Stack(
          key: const Key('scroll-indicators'),
          children: [
            Positioned(
              key: const Key('scroll-indicator-x'),
              left: x * pane.maxWidth,
              width: pane.maxWidth / s,
              bottom: 2,
              height: 4,
              child: DecoratedBox(
                decoration: BoxDecoration(
                  color: color,
                  borderRadius: BorderRadius.circular(2),
                ),
              ),
            ),
            Positioned(
              key: const Key('scroll-indicator-y'),
              top: y * pane.maxHeight,
              height: pane.maxHeight / s,
              right: 2,
              width: 4,
              child: DecoratedBox(
                decoration: BoxDecoration(
                  color: color,
                  borderRadius: BorderRadius.circular(2),
                ),
              ),
            ),
          ],
        );
      },
    ),
  );

  Widget _zoomControl() {
    final pane = _pane;
    final scale = _viewScale();
    return ZoomControl(
      percent: _zoomPercent(),
      canZoomIn: scale < largestZoom * 0.999,
      canZoomOut: pane != null && scale > _minZoom(pane) * 1.001,
      onZoomIn: () => _stepZoom(zoomIn: true),
      onZoomOut: () => _stepZoom(zoomIn: false),
      onSet: _zoomToPercent,
      onReset: _zoomToActualSize,
    );
  }

  /// The preview picture, with a marker on each point the selected line uses.
  Widget _previewWithMarkers() {
    final shown = _previewSize;
    final line = _lineSize;
    final points = _selectedPoints();
    final boxes = _selectedBoxes();
    // Marks belong to the line's result, so the picture before the line leaves them off.
    final marks = _previewIsInput ? PreviewMarks.empty : _marks;
    // The null checks repeat what _plainPreview() covers, so the code below can use both.
    if (_plainPreview() || shown == null || line == null) {
      if (!_comparing || shown == null || shown.isEmpty) {
        return Center(
          child: Padding(
            padding: const EdgeInsets.all(previewMargin),
            child: _onAlphaBackdrop(
              _alphaBackdrop,
              Image.memory(_preview!, gaplessPlayback: true),
            ),
          ),
        );
      }
      // The picture at its own size, or smaller to fit, as a plain image would be.
      return Center(
        child: Padding(
          padding: const EdgeInsets.all(previewMargin),
          child: ConstrainedBox(
            constraints: BoxConstraints(
              maxWidth: shown.width,
              maxHeight: shown.height,
            ),
            child: AspectRatio(
              aspectRatio: shown.width / shown.height,
              child: _picture(),
            ),
          ),
        ),
      );
    }
    return LayoutBuilder(
      builder: (context, constraints) {
        // A marker near the edge hangs over it. The space around the picture is part of
        // this widget so a marker there can still be grabbed.
        const margin = previewMargin;
        // The picture is drawn at its own size, or smaller to fit, as before.
        final fit = [
          1.0,
          (constraints.maxWidth - 2 * margin) / shown.width,
          (constraints.maxHeight - 2 * margin) / shown.height,
        ].reduce((a, b) => a < b ? a : b).clamp(0.01, 1.0);
        final size = Size(shown.width * fit, shown.height * fit);
        final toScreen = size.width / line.width;
        return Center(
          child: SizedBox(
            width: size.width + 2 * margin,
            height: size.height + 2 * margin,
            child: Stack(
              children: [
                Positioned(
                  left: margin,
                  top: margin,
                  width: size.width,
                  height: size.height,
                  child: SizedBox(key: _pictureKey, child: _picture()),
                ),
                if (!marks.isEmpty)
                  Positioned(
                    left: margin,
                    top: margin,
                    width: size.width,
                    height: size.height,
                    child: IgnorePointer(
                      child: CustomPaint(
                        key: const Key('preview-marks'),
                        painter: MarksPainter(
                          marks,
                          toScreen,
                          categoryStyle('Features').color,
                        ),
                      ),
                    ),
                  ),
                for (final box in boxes)
                  BoxOutline(
                    label: box.label,
                    rect: _boxOnScreen(
                      box,
                      toScreen,
                    ).shift(const Offset(margin, margin)),
                    dragging: _boxDrag?.key == box.key,
                    onStart: (mode, global) => _grabBox(box, mode, global),
                    onMove: (global) => _dragBox(global, line),
                    onDone: _dropBox,
                  ),
                for (final (key, label, saved) in points)
                  PointMarker(
                    label: label,
                    dragging: _markerDrag?.$1 == key,
                    onStart: (global) =>
                        _grabMarker(key, saved, global, line, toScreen),
                    onMove: (global) => _dragMarker(key, global, line),
                    onDone: () => _dropMarker(key),
                    // The centre of the pixel the point names.
                    at:
                        _markerAt(key, saved, line, toScreen) +
                        const Offset(margin, margin),
                    outside: _isOutside(
                      _markerDrag?.$1 == key ? _markerDrag!.$2 : saved,
                      line,
                    ),
                  ),
              ],
            ),
          ),
        );
      },
    );
  }

  /// Why the typed image path cannot be opened, or null when it can (or is empty).
  String? _imagePathProblem(String path) {
    if (path.isEmpty) {
      return null;
    }
    try {
      final type = FileSystemEntity.typeSync(path);
      if (type == FileSystemEntityType.notFound) {
        return 'File not found. Press Enter to open a path once it is right.';
      }
      if (type != FileSystemEntityType.file) {
        return 'Not a file';
      }
      File(path).openSync().closeSync();
    } on FileSystemException {
      return 'Cannot read this file';
    }
    return null;
  }

  Widget _previewPane() {
    final picking = _picking;
    if (picking != null) {
      return ColoredBox(
        color: Theme.of(context).colorScheme.surfaceContainerLow,
        child: Column(
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(12, 6, 6, 6),
              child: Row(
                children: [
                  const Icon(Icons.colorize, size: 18),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      'Click ${picking.label} to pick a color. Esc cancels.',
                      key: const Key('picking-hint'),
                    ),
                  ),
                  TextButton(
                    onPressed: () => _finishPicking(null),
                    child: const Text('Cancel'),
                  ),
                ],
              ),
            ),
            Expanded(
              child: Padding(
                padding: const EdgeInsets.all(8),
                child: EyedropperView(
                  png: picking.png,
                  image: picking.image,
                  onPicked: _finishPicking,
                ),
              ),
            ),
          ],
        ),
      );
    }
    return ColoredBox(
      // One step up the same ramp as the stack pane (surface), not the far end of it.
      color: Theme.of(context).colorScheme.surfaceContainerLow,
      child: Column(
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(12, 6, 12, 0),
            child: _PathField(
              label: 'Image path',
              value: _videoPath ?? _state['image'] as String?,
              onChanged: (value) => _openImagePath(value),
              // Use the pane's width on one line. The tooltip shows the whole path.
              wide: true,
              oneLine: true,
              revision: _imageRevision,
              check: _imagePathProblem,
            ),
          ),
          if (_preview == null)
            Expanded(
              child: Center(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    const Text(
                      'Open, drop or paste an image to preview the selected line.',
                    ),
                    const SizedBox(height: 8),
                    FilledButton.tonalIcon(
                      key: const Key('empty-open-image'),
                      onPressed: _busy ? null : _openImage,
                      icon: const Icon(Icons.image_outlined),
                      label: const Text('Choose an image'),
                    ),
                  ],
                ),
              ),
            )
          else ...[
            if (_previewLabel != null)
              Padding(
                padding: const EdgeInsets.all(8),
                // The chips keep one row of fixed height. When the pane is too narrow for
                // them all they scroll sideways, and the title always keeps some room.
                child: LayoutBuilder(
                  builder: (context, header) => Row(
                    children: [
                      Expanded(child: _previewTitle()),
                      ConstrainedBox(
                        constraints: BoxConstraints(
                          maxWidth: math.max(0, header.maxWidth - 160),
                        ),
                        child: SingleChildScrollView(
                          key: const Key('preview-chips'),
                          scrollDirection: Axis.horizontal,
                          reverse: true,
                          child: Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              _alphaBackdropChip(),
                              if (_hasRestorationLine) _restoreNoteChip(),
                              // Kept in the row (just hidden) so the toolbar does not shift as the
                              // selected line changes.
                              Visibility(
                                visible: _hasSelection,
                                maintainSize: true,
                                maintainState: true,
                                maintainAnimation: true,
                                child: Padding(
                                  padding: const EdgeInsets.only(right: 6),
                                  child: FilterChip(
                                    // Only the visible chip carries the key: a hidden one is not there to use.
                                    key: _hasSelection
                                        ? const Key('show-selection')
                                        : null,
                                    visualDensity: VisualDensity.compact,
                                    avatar: const Icon(
                                      Icons.highlight_alt,
                                      size: 16,
                                    ),
                                    label: const Text('Show selection'),
                                    tooltip: 'Tint the selected pixels red',
                                    selected: _showSelection,
                                    onSelected: (on) {
                                      setState(() => _showSelection = on);
                                      unawaited(_loadPreview());
                                    },
                                  ),
                                ),
                              ),
                              if (_selection != null && !_previewIsInput)
                                Padding(
                                  padding: const EdgeInsets.only(right: 6),
                                  child: FilterChip(
                                    key: const Key('compare'),
                                    visualDensity: VisualDensity.compact,
                                    avatar: const Icon(Icons.compare, size: 16),
                                    label: const Text('Compare'),
                                    tooltip: _compareNote ?? 'Slide a line across the picture to see it before and after the selected line',
                                    selected: _compare,
                                    onSelected: (on) {
                                      setState(() {
                                        _compare = on;
                                        // Each reveal starts with the line in the middle.
                                        _split = 0.5;
                                        if (!on) {
                                          _before = null;
                                          _compareNote = null;
                                        }
                                      });
                                      unawaited(_loadPreview());
                                    },
                                  ),
                                ),
                              if (_wantsInputView() ||
                                  _showResult && _selectedLineMovesPixels())
                                FilterChip(
                                  key: const Key('show-result'),
                                  visualDensity: VisualDensity.compact,
                                  label: const Text('Show result'),
                                  tooltip: 'Show what the selected line makes, instead of its box over the picture it works on',
                                  selected: _showResult,
                                  onSelected: (on) {
                                    setState(() => _showResult = on);
                                    unawaited(_loadPreview());
                                  },
                                ),
                            ],
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            if (_compareWanted)
              Padding(
                padding: const EdgeInsets.fromLTRB(12, 0, 12, 6),
                child: Wrap(
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: _compareChoices(),
                ),
              ),
            if (_compareWanted && _compareNote != null)
              Padding(
                padding: const EdgeInsets.fromLTRB(12, 0, 12, 6),
                child: Text(
                  _compareNote!,
                  key: const Key('compare-note'),
                  style: Theme.of(context).textTheme.bodySmall,
                ),
              ),
            Expanded(
              child: Stack(
                children: [
                  // The controls have a strip of their own below the picture, so they
                  // never cover its corner. The strip is fixed, so the pane (and the
                  // fit) do not change when the zoom popup opens.
                  Positioned.fill(
                    bottom: 52,
                    child: LayoutBuilder(
                      builder: (context, pane) {
                        if (_pane != pane) {
                          // The zoom bar below the picture reads the pane size, and is built
                          // before this runs.
                          WidgetsBinding.instance.addPostFrameCallback((_) {
                            if (mounted) {
                              setState(() {});
                            }
                          });
                        }
                        _pane = pane;
                        final minZoom = _minZoom(pane);
                        // The view cannot shrink past its pan boundary, so the boundary is as large
                        // as the smallest zoom needs: at that zoom the boundary is the pane, which
                        // holds the picture in the middle. Closer in, it leaves that much room to
                        // pan, never unbounded, and Fit brings the picture back.
                        // A picture that cannot zoom out keeps no margin, as before, so it
                        // cannot be panned at its fitted size.
                        final room = minZoom >= 1
                            ? 0.0
                            : (1 / minZoom - 1) / 2 + 0.01;
                        final viewer = InteractiveViewer(
                          key: const Key('preview-viewer'),
                          transformationController: _view,
                          // Zoom out to see the picture from a distance, down to 64 points across.
                          minScale: minZoom,
                          maxScale: largestZoom,
                          boundaryMargin: EdgeInsets.symmetric(
                            horizontal: pane.maxWidth * room,
                            vertical: pane.maxHeight * room,
                          ),
                          // Dragging a marker or a box moves it, not the view.
                          panEnabled:
                              _markerDrag == null &&
                              _boxDrag == null &&
                              !_splitDragging,
                          child: _previewWithMarkers(),
                        );
                        return Stack(
                          fit: StackFit.expand,
                          children: [
                            Semantics(
                              container: true,
                              image: true,
                              label: _previewLabel == null
                                  ? 'Preview'
                                  : 'Preview: ${[?_imageName(), _previewLabel!].join(', ')}',
                              child: viewer,
                            ),
                            _scrollIndicators(pane),
                          ],
                        );
                      },
                    ),
                  ),
                  Positioned(
                    right: 12,
                    bottom: 4,
                    child: ListenableBuilder(
                      listenable: _view,
                      builder: (context, _) => Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          ActionChip(
                            key: const Key('reset-view'),
                            visualDensity: VisualDensity.compact,
                            avatar: const Icon(
                              Icons.fit_screen_outlined,
                              size: 16,
                            ),
                            label: const Text('Fit'),
                            tooltip: 'Put the picture back to fit the window',
                            onPressed: _view.value.isIdentity()
                                ? null
                                : _resetView,
                          ),
                          const SizedBox(width: 6),
                          ActionChip(
                            key: const Key('actual-size'),
                            visualDensity: VisualDensity.compact,
                            label: const Text('100%'),
                            tooltip: 'One image pixel per screen point',
                            onPressed: _zoomToActualSize,
                          ),
                          const SizedBox(width: 6),
                          _zoomControl(),
                        ],
                      ),
                    ),
                  ),
                ],
              ),
            ),
            if (_videoPath != null && _videoFrames > 0)
              VideoFrameBar(
                frame: _videoScrub ?? _videoFrame,
                frames: _videoFrames,
                onScrub: _scrubTo,
                onCommit: (frame) {
                  setState(() => _videoScrub = null);
                  unawaited(_showFrame(frame));
                },
              ),
          ],
          if (_busy) const LinearProgressIndicator(),
          if (_busy && _modelLine != null)
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 2),
              child: Text(
                _modelLine!,
                key: const Key('model-status'),
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
                style: Theme.of(context).textTheme.bodySmall,
              ),
            ),
        ],
      ),
    );
  }

  /// A labeled checkbox kept short enough to sit on one batch-bar line.
  Widget _barCheck({
    required Key key,
    required String label,
    required bool value,
    required ValueChanged<bool> onChanged,
  }) {
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Checkbox(
          key: key,
          visualDensity: VisualDensity.compact,
          materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
          value: value,
          onChanged: (next) => onChanged(next ?? false),
        ),
        Text(label),
      ],
    );
  }

  Widget _batchBar() {
    // The folder buttons keep one width so the two path fields start at the same place.
    Widget folderButton(String label, VoidCallback onPressed) => SizedBox(
      width: 148,
      child: OutlinedButton.icon(
        onPressed: onPressed,
        icon: const Icon(Icons.folder_open, size: 18),
        label: Text(label, maxLines: 1, softWrap: false),
      ),
    );
    return Padding(
      padding: const EdgeInsets.fromLTRB(8, 4, 8, 4),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          // Each path gets the bar's full width and wraps, so a long path is shown whole.
          Row(
            crossAxisAlignment: CrossAxisAlignment.center,
            children: [
              folderButton('Input folder', () => _pickFolder(true)),
              const SizedBox(width: 8),
              Expanded(
                child: _PathField(
                  key: _inputFieldKey,
                  highlight: _overInput,
                  wide: true,
                  label: 'Input path',
                  value: _input,
                  onChanged: (value) => setState(() {
                    _input = value.isEmpty ? null : value;
                    // Typing a folder by hand means running that folder, not the dropped images.
                    _pickedList = false;
                  }),
                ),
              ),
              if (_pickedList) ...[
                const SizedBox(width: 8),
                InputChip(
                  key: const Key('picked-images'),
                  avatar: const Icon(Icons.photo_library_outlined, size: 16),
                  label: Text('${_folderImages.length} dropped images'),
                  tooltip: _output == null
                      ? 'Run uses only these images and saves each result beside its original'
                      : 'Run uses only these images',
                  onDeleted: _clearPickedList,
                  deleteButtonTooltipMessage: 'Run the input folder instead',
                ),
              ],
              const SizedBox(width: 4),
              _barCheck(
                key: const Key('subfolders'),
                label: 'Subfolders',
                value: _recursive,
                onChanged: (value) {
                  setState(() => _recursive = value);
                  final folder = _input;
                  if (_folderImages.isNotEmpty && folder != null) {
                    unawaited(_openFolder(folder));
                  }
                },
              ),
            ],
          ),
          const SizedBox(height: 6),
          Row(
            children: [
              folderButton('Output folder', () => _pickFolder(false)),
              const SizedBox(width: 8),
              Expanded(
                child: _PathField(
                  key: _outputFieldKey,
                  highlight: _overOutput,
                  wide: true,
                  label: 'Output path',
                  value: _output,
                  onChanged: (value) =>
                      setState(() => _output = value.isEmpty ? null : value),
                ),
              ),
            ],
          ),
          if (_status(_runBlock()) case final status?)
            Padding(
              padding: const EdgeInsets.only(top: 4, left: 156),
              child: Text(
                status,
                key: status == 'Results are saved beside the originals.'
                    ? const Key('beside-hint')
                    : null,
                style: Theme.of(context).textTheme.bodySmall,
              ),
            ),
        ],
      ),
    );
  }

  String? _status(String? block) {
    if (_batchRunning) {
      final model = _modelLine;
      return model == null ? _batchProgress : '$_batchProgress · $model';
    }
    if (block != null) {
      return block;
    }
    if (_pickedList && _output == null) {
      return 'Results are saved beside the originals.';
    }
    return null;
  }
}

/// A thin vertical rule that groups toolbar buttons.
class _ToolbarDivider extends StatelessWidget {
  const _ToolbarDivider();

  @override
  Widget build(BuildContext context) => const SizedBox(
    height: 24,
    child: VerticalDivider(width: 17, indent: 2, endIndent: 2),
  );
}

class _PathField extends StatefulWidget {
  const _PathField({
    required this.label,
    this.value,
    this.onChanged,
    this.highlight = false,
    this.wide = false,
    this.oneLine = false,
    this.revision = 0,
    this.check,
    super.key,
  });

  /// Keep a wide field on one line, scrolling a long path instead of wrapping it.
  final bool oneLine;

  /// Changes when the document reopens its image: the field then shows `value` again.
  final int revision;

  /// What is wrong with the text, if anything. Shown under the field.
  final String? Function(String text)? check;

  /// Take the full width and wrap a long path onto more lines instead of scrolling it.
  final bool wide;

  final String label;

  /// Draw the field as a drop target, while a drag hovers over it.
  final bool highlight;
  final String? value;
  final ValueChanged<String>? onChanged;

  @override
  State<_PathField> createState() => _PathFieldState();
}

class _PathFieldState extends State<_PathField> {
  late final TextEditingController _controller = TextEditingController(
    text: widget.value ?? '',
  );

  @override
  void didUpdateWidget(_PathField oldWidget) {
    super.didUpdateWidget(oldWidget);
    // Follow the document when it names a different image (opened with the button, dropped,
    // or set by an agent). Rebuilds that leave the image alone must not overwrite typing.
    final next = widget.value;
    final reopened = widget.revision != oldWidget.revision;
    if ((next != oldWidget.value || reopened) &&
        next != null &&
        next != _controller.text) {
      _controller.text = next;
    }
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      width: widget.wide ? double.infinity : 280,
      child: ListenableBuilder(
        listenable: _controller,
        builder: (context, _) => Tooltip(
          message: _controller.text.isEmpty ? widget.label : _controller.text,
          waitDuration: const Duration(milliseconds: 600),
          child: _field(context),
        ),
      ),
    );
  }

  Widget _field(BuildContext context) {
    return TextField(
      controller: _controller,
      textAlign: TextAlign.start,
      // A wide field wraps. Enter still finishes the path instead of adding a new line.
      minLines: 1,
      maxLines: widget.wide && !widget.oneLine ? 4 : 1,
      keyboardType: widget.wide && !widget.oneLine
          ? TextInputType.multiline
          : null,
      textInputAction: TextInputAction.done,
      style: widget.wide ? const TextStyle(fontSize: 13) : null,
      // Only what the user types is reported. A path filled in by a drop is not, so setting
      // the text during a rebuild cannot trigger another update.
      onChanged: (text) {
        // A path never holds a line break. One pasted or typed is dropped.
        if (text.contains('\n')) {
          final flat = text.replaceAll('\n', '');
          _controller.value = TextEditingValue(
            text: flat,
            selection: TextSelection.collapsed(offset: flat.length),
          );
          text = flat;
        }
        widget.onChanged?.call(text.trim());
      },
      decoration: InputDecoration(
        labelText: widget.label,
        isDense: true,
        errorText: widget.check?.call(_controller.text.trim()),
        filled: widget.highlight,
        fillColor: widget.highlight
            ? Theme.of(context).colorScheme.primary.withValues(alpha: 0.12)
            : null,
        enabledBorder: widget.highlight
            ? OutlineInputBorder(
                borderSide: BorderSide(
                  color: Theme.of(context).colorScheme.primary,
                  width: 2,
                ),
              )
            : null,
      ),
    );
  }
}

List<Map<String, dynamic>> _maps(Object? value) {
  if (value is! List) {
    return [];
  }
  return value
      .whereType<Map>()
      .map((item) => Map<String, dynamic>.from(item))
      .toList();
}

class _CatalogDialog extends StatefulWidget {
  const _CatalogDialog({required this.catalog, this.recent = const []});

  final List<Map<String, dynamic>> catalog;

  /// Ids of operations added lately, newest first. Shown on top while nothing is filtered.
  final List<String> recent;

  @override
  State<_CatalogDialog> createState() => _CatalogDialogState();
}

class _CatalogDialogState extends State<_CatalogDialog> {
  String _query = '';
  String? _group;
  late final TextEditingController _search = TextEditingController()
    ..addListener(() {
      if (_search.text != _query) {
        setState(() => _query = _search.text);
      }
    });

  @override
  void dispose() {
    _search.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final query = _query.toLowerCase();
    final present = widget.catalog
        .map((spec) => spec['category'] as String?)
        .toSet();
    final groups = [
      ...categoryOrder.where(present.contains),
      ...present.whereType<String>().where(
        (name) => !categoryOrder.contains(name),
      ),
    ];
    final matches = widget.catalog.where((spec) {
      final id = (spec['id'] as String? ?? '').toLowerCase();
      final name = (spec['name'] as String? ?? '').toLowerCase();
      final inGroup = _group == null || spec['category'] == _group;
      return inGroup &&
          (query.isEmpty || id.contains(query) || name.contains(query));
    }).toList();
    final recent = _query.isEmpty && _group == null
        ? [
            for (final id in widget.recent)
              for (final spec in widget.catalog)
                if (spec['id'] == id) spec,
          ]
        : <Map<String, dynamic>>[];
    final total = widget.catalog.length;
    Widget tile(Map<String, dynamic> spec) => ListTile(
      dense: true,
      visualDensity: VisualDensity.compact,
      leading: CategoryBadge(
        category: spec['category'] as String?,
        operation: spec['id'] as String?,
      ),
      title: Text(
        spec['name'] as String? ?? '',
        style: const TextStyle(fontSize: 13),
      ),
      subtitle: Text(
        '${spec['category']}',
        style: const TextStyle(fontSize: 11),
      ),
      // Operations whose heavy step can run on the GPU (Settings).
      trailing: spec['gpu'] == true
          ? Tooltip(
              message: 'Can run on the GPU (Settings, Enable GPU)',
              child: Container(
                key: Key('gpu-tag-${spec['id']}'),
                padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
                decoration: BoxDecoration(
                  border: Border.all(
                    color: Theme.of(context).colorScheme.primary,
                  ),
                  borderRadius: BorderRadius.circular(4),
                ),
                child: Text(
                  'GPU',
                  style: TextStyle(
                    fontSize: 10,
                    color: Theme.of(context).colorScheme.primary,
                  ),
                ),
              ),
            )
          : null,
      onTap: () => Navigator.pop(context, spec['id'] as String),
    );
    return AlertDialog(
      title: Row(
        children: [
          const Expanded(child: Text('Add operation')),
          IconButton(
            key: const Key('catalog-close'),
            tooltip: 'Close (Esc)',
            onPressed: () => Navigator.pop(context),
            icon: const Icon(Icons.close),
          ),
        ],
      ),
      content: SizedBox(
        width: 460,
        height: 460,
        child: Column(
          children: [
            TextField(
              key: const Key('catalog-search'),
              controller: _search,
              autofocus: true,
              decoration: const InputDecoration(labelText: 'Search'),
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 4,
              runSpacing: 4,
              children: [
                for (final group in groups)
                  Tooltip(
                    message: group,
                    child: ChoiceChip(
                      key: Key('group-$group'),
                      // Icon and name, so the colors in the stack read as groups.
                      avatar: Icon(
                        categoryStyle(group).icon,
                        size: 16,
                        color: categoryStyle(group).color,
                      ),
                      label: Text(
                        categoryStyle(group).label,
                        style: const TextStyle(fontSize: 12),
                      ),
                      showCheckmark: false,
                      visualDensity: VisualDensity.compact,
                      selected: _group == group,
                      onSelected: (on) =>
                          setState(() => _group = on ? group : null),
                    ),
                  ),
              ],
            ),
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 4),
              child: Align(
                alignment: Alignment.centerLeft,
                child: Text(
                  matches.length == total
                      ? '$total operations'
                      : '${matches.length} of $total operations',
                  key: const Key('catalog-count'),
                  style: Theme.of(context).textTheme.bodySmall,
                ),
              ),
            ),
            Expanded(
              child: ListView(
                children: [
                  if (recent.isNotEmpty) ...[
                    Padding(
                      padding: const EdgeInsets.fromLTRB(16, 4, 16, 0),
                      child: Text(
                        'Recent',
                        key: const Key('catalog-recent'),
                        style: Theme.of(context).textTheme.labelMedium,
                      ),
                    ),
                    for (final spec in recent) tile(spec),
                    const Divider(),
                  ],
                  for (final spec in matches) tile(spec),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _OptionsDialog extends StatefulWidget {
  const _OptionsDialog({
    required this.spec,
    required this.params,
    this.canPick = false,
    this.colorFrom,
  });

  final Map<String, dynamic> spec;
  final Map<String, dynamic> params;

  /// The line above whose color this line uses, when there is one.
  final String? colorFrom;

  /// An image is open, so color fields offer the eyedropper.
  final bool canPick;

  @override
  State<_OptionsDialog> createState() => _OptionsDialogState();
}

class _OptionsDialogState extends State<_OptionsDialog> {
  late Map<String, dynamic> _values;
  String? _error;
  bool _closed = false;

  @override
  void initState() {
    super.initState();
    _values = Map<String, dynamic>.from(widget.params);
    // A line saved before a setting existed has no value for it. Show and send the default
    // instead of nothing, which would read "null" and then fail to apply.
    for (final param in _params) {
      final key = param['key'] as String;
      _values[key] ??= _defaultOf(param);
    }
    HardwareKeyboard.instance.addHandler(_enterApplies);
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_enterApplies);
    super.dispose();
  }

  /// Enter applies the dialog. A text field would otherwise keep the key, and a
  /// choices menu that is open still uses Enter to pick its item.
  bool _enterApplies(KeyEvent event) {
    if (event is! KeyDownEvent) {
      return false;
    }
    final key = event.logicalKey;
    if (key != LogicalKeyboardKey.enter &&
        key != LogicalKeyboardKey.numpadEnter) {
      return false;
    }
    final keyboard = HardwareKeyboard.instance;
    if (keyboard.isShiftPressed ||
        keyboard.isControlPressed ||
        keyboard.isAltPressed ||
        keyboard.isMetaPressed) {
      return false;
    }
    final route = ModalRoute.of(context);
    if (route == null || !route.isCurrent) {
      return false;
    }
    _apply();
    return true;
  }

  /// The settings in the order the dialog shows them. Four sides read top, right,
  /// bottom, left (the CSS order) whatever order the engine lists them in.
  List<Map<String, dynamic>> get _params {
    final params = _maps(widget.spec['params']);
    const sides = ['top', 'right', 'bottom', 'left'];
    final slots = [
      for (var i = 0; i < params.length; i++)
        if (sides.contains(params[i]['key'])) i,
    ];
    if (slots.length != sides.length) {
      return params;
    }
    final bySide = {for (final i in slots) params[i]['key']: params[i]};
    final ordered = [...params];
    for (var n = 0; n < slots.length; n++) {
      ordered[slots[n]] = bySide[sides[n]]!;
    }
    return ordered;
  }

  /// The engine's default for [param], or zeros for a shape with none.
  static Object? _defaultOf(Map<String, dynamic> param) {
    final kind = param['kind'];
    return param['default'] ??
        (kind == 'rect'
            ? [0.0, 0.0, 0.0, 0.0]
            : (kind == 'point' || kind == 'size' || kind == 'range')
            ? [0.0, 0.0]
            : null);
  }

  /// Bumped by Reset so the fields are built again from the default values.
  int _generation = 0;

  void _resetToDefaults() {
    setState(() {
      for (final param in _params) {
        _values[param['key'] as String] = _defaultOf(param);
      }
      _error = null;
      _generation++;
    });
  }

  /// The unit after a number: px for pixels, % and ° for percent and angles.
  static String? _unit(Map<String, dynamic> param) {
    final kind = param['kind'];
    if (param['pixels'] == true &&
        (kind == 'int' || kind == 'float' || kind == 'size')) {
      return 'px';
    }
    return switch (kind) {
      'percent' => '%',
      'angle' => '°',
      _ => null,
    };
  }

  /// A color line above stands in for the setting [key] until the user takes the color back.
  bool _setColorApplies(String key) =>
      widget.colorFrom != null &&
      (key == 'color' || key == 'background') &&
      _params.any((param) => param['key'] == 'override_color');

  /// The user chose a color of their own here, so it must be the one used.
  void _takeColor(String key) {
    if (_setColorApplies(key)) {
      _values['override_color'] = true;
    }
  }

  /// A number typed by hand: spaces around it and a decimal comma are fine.
  static double? _number(Object? value) {
    if (value is num) {
      return value.isFinite ? value.toDouble() : null;
    }
    final parsed = double.tryParse('$value'.trim().replaceAll(',', '.'));
    return parsed != null && parsed.isFinite ? parsed : null;
  }

  void _apply() {
    if (_closed || !mounted) {
      return;
    }
    final next = <String, dynamic>{};
    for (final param in _params) {
      final key = param['key'] as String;
      final kind = param['kind'] as String? ?? 'string';
      final value = _values[key];
      if (kind == 'int') {
        final number = _number(value);
        final parsed = number != null && number == number.roundToDouble()
            ? number.toInt()
            : null;
        if (parsed == null) {
          setState(() => _error = '${param['label']} must be an integer.');
          return;
        }
        next[key] = parsed;
      } else if (kind == 'float' || kind == 'percent' || kind == 'angle') {
        final parsed = _number(value);
        if (parsed == null) {
          setState(() => _error = '${param['label']} must be a number.');
          return;
        }
        next[key] = parsed;
      } else if (kind == 'rect' ||
          kind == 'point' ||
          kind == 'size' ||
          kind == 'range') {
        final numbers = value is List
            ? [for (final item in value) _number(item)]
            : const <double?>[];
        if (numbers.length < (kind == 'rect' ? 4 : 2) ||
            numbers.any((item) => item == null)) {
          setState(() => _error = '${param['label']} needs numbers.');
          return;
        }
        next[key] = [for (final item in numbers) item!];
      } else {
        next[key] = value;
      }
    }
    _closed = true;
    Navigator.pop(context, next);
  }

  @override
  Widget build(BuildContext context) {
    return AlertDialog(
      title: Text(widget.spec['name'] as String? ?? 'Options'),
      content: SizedBox(
        width: 420,
        child: SingleChildScrollView(
          child: Column(
            key: ValueKey('options-$_generation'),
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              for (final param in _params) _editor(param),
              if (_error != null)
                Padding(
                  padding: const EdgeInsets.only(top: 8),
                  child: Text(
                    _error!,
                    style: TextStyle(
                      color: Theme.of(context).colorScheme.error,
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
      actions: [
        TextButton(
          key: const Key('options-reset'),
          onPressed: _resetToDefaults,
          child: const Text('Reset to defaults'),
        ),
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: const Text('Cancel'),
        ),
        FilledButton(onPressed: _apply, child: const Text('Apply')),
      ],
    );
  }

  Widget _editor(Map<String, dynamic> param) {
    final key = param['key'] as String;
    final label = param['label'] as String? ?? key;
    final kind = param['kind'] as String? ?? 'string';
    final value = _values[key];
    if (isColorParam(widget.spec['id'] as String? ?? '', param)) {
      final shown = colorFromHex('$value');
      final usesSet =
          _setColorApplies(key) && _values['override_color'] != true;
      return Padding(
        padding: const EdgeInsets.symmetric(vertical: 4),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Container(
                  key: Key('swatch-$key'),
                  width: 28,
                  height: 28,
                  decoration: BoxDecoration(
                    color: shown ?? Colors.transparent,
                    border: Border.all(
                      color: Theme.of(context).colorScheme.outline,
                    ),
                    borderRadius: BorderRadius.circular(6),
                  ),
                  child: shown == null
                      ? const Icon(Icons.question_mark, size: 14)
                      : null,
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: TextFormField(
                    key: Key('color-$key'),
                    initialValue: '$value',
                    decoration: InputDecoration(labelText: label),
                    onChanged: (text) => setState(() {
                      _values[key] = text;
                      _takeColor(key);
                    }),
                  ),
                ),
                IconButton(
                  key: Key('pick-$key'),
                  tooltip: widget.canPick
                      ? 'Pick a color from the image'
                      : 'Open an image to pick a color from it',
                  icon: const Icon(Icons.colorize),
                  onPressed: widget.canPick
                      ? () {
                          // A color picked here is meant to be used.
                          _takeColor(key);
                          Navigator.pop(
                            context,
                            _PickColor(key, Map<String, dynamic>.from(_values)),
                          );
                        }
                      : null,
                ),
              ],
            ),
            if (usesSet)
              Padding(
                padding: const EdgeInsets.only(top: 4),
                child: Text(
                  'Using the color from ${widget.colorFrom}. Change this color, or turn on Override set color, to use your own.',
                  key: Key('set-color-$key'),
                  style: Theme.of(context).textTheme.bodySmall,
                ),
              ),
          ],
        ),
      );
    }
    if (kind == 'bool') {
      return SwitchListTile(
        contentPadding: EdgeInsets.zero,
        title: Text(label),
        value: value == true,
        onChanged: (next) => setState(() => _values[key] = next),
      );
    }
    if (kind == 'enum') {
      final choices =
          (param['choices'] as List?)?.map((item) => '$item').toList() ?? [];
      return DropdownButtonFormField<String>(
        initialValue: choices.contains('$value')
            ? '$value'
            : (choices.isEmpty ? null : choices.first),
        decoration: InputDecoration(labelText: label),
        items: [
          for (final choice in choices)
            DropdownMenuItem(value: choice, child: Text(choice)),
        ],
        onChanged: (next) => setState(() => _values[key] = next),
      );
    }
    if (kind == 'rect' ||
        kind == 'point' ||
        kind == 'size' ||
        kind == 'range') {
      final count = kind == 'rect' ? 4 : 2;
      final numbers = value is List ? value : List.filled(count, 0);
      return Padding(
        padding: const EdgeInsets.symmetric(vertical: 8),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(label),
            Row(
              children: [
                for (var i = 0; i < count; i++)
                  Expanded(
                    child: Padding(
                      padding: const EdgeInsets.only(right: 8),
                      child: TextFormField(
                        initialValue: '${numbers.length > i ? numbers[i] : 0}',
                        decoration: InputDecoration(
                          labelText: ['x', 'y', 'w', 'h'][i],
                          suffixText: param['pixels'] == true ? 'px' : null,
                        ),
                        onChanged: (text) {
                          // Start from what the other fields hold now, not what they held
                          // when the dialog opened, or editing x then y would undo x.
                          final current = _values[key];
                          final next = List<Object?>.from(
                            current is List ? current : numbers,
                          );
                          while (next.length < count) {
                            next.add(0);
                          }
                          next[i] = text;
                          _values[key] = next;
                        },
                      ),
                    ),
                  ),
              ],
            ),
          ],
        ),
      );
    }
    return TextFormField(
      initialValue: '$value',
      decoration: InputDecoration(labelText: label, suffixText: _unit(param)),
      onChanged: (text) => _values[key] = text,
    );
  }
}

/// The deepest folder that holds every path in [paths]. One path gives its own folder.
@visibleForTesting
String commonFolder(List<String> paths) {
  final separator = paths.first.contains(r'\') && !paths.first.contains('/')
      ? r'\'
      : '/';
  List<String> folderOf(String path) {
    final parts = path.split(separator);
    return parts.sublist(0, parts.length - 1);
  }

  var common = folderOf(paths.first);
  for (final path in paths.skip(1)) {
    final parts = folderOf(path);
    var same = 0;
    while (same < common.length &&
        same < parts.length &&
        common[same] == parts[same]) {
      same++;
    }
    common = common.sublist(0, same);
  }
  final joined = common.join(separator);
  return joined.isEmpty ? separator : joined;
}

/// The options dialog asks to pick a color for [key]. [values] are the dialog's current,
/// not yet applied, values, so nothing typed is lost when the dialog opens again.
class _PickColor {
  const _PickColor(this.key, this.values);

  final String key;
  final Map<String, dynamic> values;
}

/// A color pick in progress.
class _Picking {
  const _Picking({
    required this.line,
    required this.key,
    required this.values,
    required this.png,
    required this.image,
    required this.label,
  });

  final Map<String, dynamic> line;
  final String key;
  final Map<String, dynamic> values;
  final Uint8List png;
  final SampledImage image;
  final String label;
}

/// A point or box setting of the selected line, in that line's pixels.
class _Shape {
  const _Shape({
    required this.key,
    required this.label,
    required this.kind,
    required this.percent,
    required this.rect,
  });

  final String key;
  final String label;

  /// `point` or `rect`. A point is a zero-size rect at its position.
  final String kind;

  /// The setting is stored as percent of the picture, not pixels.
  final bool percent;
  final Rect rect;
}

/// A box outline held by the pointer.
class _BoxDrag {
  const _BoxDrag(
    this.shape,
    this.mode,
    this.start,
    this.startLocal,
    this.current,
  );

  final _Shape shape;
  final BoxHandle mode;
  final Rect start;
  final Offset startLocal;
  final Rect current;

  String get key => shape.key;

  _BoxDrag moved(Rect next) => _BoxDrag(shape, mode, start, startLocal, next);
}
