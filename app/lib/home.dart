import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:bedabelizer/category_style.dart';
import 'package:bedabelizer/engine.dart';
import 'package:desktop_drop/desktop_drop.dart';
import 'package:file_selector/file_selector.dart';
import 'package:material_ui/material_ui.dart';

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
  String? _previewLabel;
  String? _banner;
  String? _input;
  String? _openingPath;
  bool _dragging = false;
  String? _output;
  bool _recursive = false;
  bool _dryRun = false;
  bool _busy = false;
  double _stackFraction = 0.34;
  bool _batchRunning = false;
  bool _agentControl = false;
  String? _controlSocket;
  int _rev = 0;
  String? _batchProgress;
  Timer? _progressTimer;

  @override
  void initState() {
    super.initState();
    _refresh();
    if (Platform.environment['BEDABELIZER_CONTROL'] == '1') {
      unawaited(_setAgentControl(true));
    }
  }

  List<Map<String, dynamic>> get _lines => _maps(_state['lines']);

  List<Map<String, dynamic>> get _alerts => _maps(_state['alerts']);

  int? get _selection => (_state['selection'] as num?)?.toInt();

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
    final response = await _call({'op': 'preview', 'quality': 'proxy'});
    await _finishPreview(seq, response);
  }

  Future<void> _finishPreview(int seq, Map<String, dynamic>? response) async {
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
    _applyPreview(preview);
    if (preview['proxy'] == true) {
      unawaited(_settleFull(seq));
    }
  }

  /// Replace a proxy preview with the full-resolution one after a short pause. Any new
  /// request or edit in between cancels it.
  Future<void> _settleFull(int seq) async {
    await Future<void>.delayed(const Duration(milliseconds: 250));
    if (seq != _previewSeq || !mounted) {
      return;
    }
    final response = await _call({'op': 'preview', 'quality': 'full'});
    if (seq != _previewSeq || !mounted) {
      return;
    }
    final preview = response?['preview'];
    if (preview is Map<String, dynamic>) {
      _applyPreview(preview);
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

  Future<void> _add() async {
    final id = await showDialog<String>(
      context: context,
      builder: (context) => _CatalogDialog(catalog: _catalog),
    );
    if (id != null) {
      await _mutate({'op': 'insert', 'fn': id});
    }
  }

  Future<void> _edit(Map<String, dynamic> line) async {
    final spec = _spec(line['fn'] as String? ?? '');
    if (spec == null) {
      return;
    }
    final params = await showDialog<Map<String, dynamic>>(
      context: context,
      builder: (context) => _OptionsDialog(
        spec: spec,
        params: Map<String, dynamic>.from(line['params'] as Map? ?? {}),
      ),
    );
    if (params != null) {
      await _mutate({'op': 'params', 'id': line['id'], 'params': params});
    }
  }

  Future<void> _openImagePath(String path) async {
    // The path field reports a change when a drop fills it in. That call arrives while
    // this one is still running, so the same path is not opened twice.
    if (!File(path).existsSync() || path == _openingPath) {
      return;
    }
    _openingPath = path;
    setState(() => _busy = true);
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

  /// Files or folders dropped on the window. The first image is previewed through the
  /// stack. A folder with no image beside it becomes the batch input folder.
  Future<void> _handleDrop(List<String> paths) async {
    if (paths.isEmpty) {
      return;
    }
    final images = paths.where(_looksLikeImage).toList();
    if (images.isNotEmpty) {
      await _openImagePath(images.first);
      return;
    }
    final folders = paths.where(FileSystemEntity.isDirectorySync).toList();
    if (folders.isNotEmpty) {
      setState(() => _input = folders.first);
      return;
    }
    setState(
      () => _banner =
          'Drop an image file (PNG, JPEG, WebP, TIFF, ...) to preview it.',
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
      ],
    );
    if (file == null) {
      return;
    }
    await _openImagePath(file.path);
  }

  void _applyPreview(Object? preview) {
    if (preview is! Map<String, dynamic>) {
      return;
    }
    final png = preview['png'];
    if (png is! String || !mounted) {
      return;
    }
    setState(() {
      _preview = base64Decode(png);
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
      if (input) {
        _input = path;
      } else {
        _output = path;
      }
    });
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
    await _call({'op': 'state'});
    await _loadPreview();
  }

  @override
  void dispose() {
    _agentControl = false;
    _progressTimer?.cancel();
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

  Future<void> _cancelBatch() async {
    try {
      await widget.engine.call({'op': 'batch_cancel'});
    } catch (_) {
      // The run ends on its own if the cancel call is lost.
    }
  }

  Future<void> _run() async {
    final block = _runBlock();
    if (block != null || _input == null || _output == null) {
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
    final response = await _call({
      'op': 'batch',
      'input': _input,
      'output': _output,
      'recursive': _recursive,
      'dry_run': _dryRun,
    });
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

  String? _runBlock() {
    if (_alerts.isNotEmpty) {
      return 'Fix the alerts before running.';
    }
    if (_input == null) {
      return 'Choose an input folder.';
    }
    if (_output == null) {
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
    return Scaffold(
      appBar: AppBar(
        title: const Text('BeDabelizer'),
        actions: [
          TextButton(
            onPressed: _busy ? null : _openImage,
            child: const Text('Open image'),
          ),
          TextButton(
            onPressed: _busy ? null : _openStack,
            child: const Text('Open stack'),
          ),
          TextButton(
            onPressed: _busy ? null : _saveStack,
            child: const Text('Save stack'),
          ),
          TextButton(
            onPressed: _busy ? null : () => _mutate({'op': 'new'}),
            child: const Text('New'),
          ),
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
        ],
      ),
      body: DropTarget(
        key: const Key('drop-target'),
        onDragEntered: (_) => setState(() => _dragging = true),
        onDragExited: (_) => setState(() => _dragging = false),
        onDragDone: (details) {
          setState(() => _dragging = false);
          unawaited(_handleDrop([for (final file in details.files) file.path]));
        },
        child: Stack(
          children: [
            Positioned.fill(
              child: Column(
                children: [
                  if (_banner != null)
                    MaterialBanner(
                      content: Text(_banner!),
                      actions: [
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
                              child: _stackPane(),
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
                  _batchBar(block),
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
                      'Drop an image to see the stack applied to it',
                      style: Theme.of(context).textTheme.titleMedium,
                    ),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }

  Widget _stackPane() {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(12, 8, 4, 8),
          child: Row(
            children: [
              const Text('Stack'),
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
          child: _lines.isEmpty
              ? const Center(child: Text('Add an operation to start.'))
              : ListView.builder(
                  padding: const EdgeInsets.symmetric(vertical: 4),
                  itemCount: _lines.length,
                  itemBuilder: (context, index) => _lineTile(index),
                ),
        ),
        const Divider(height: 1),
        Tooltip(
          message: _agentControl
              ? 'Agents can edit this window. Socket: ${_controlSocket ?? ''}'
              : 'Let the command line and AI agents edit this window',
          child: Padding(
            padding: const EdgeInsets.fromLTRB(12, 4, 4, 4),
            child: Row(
              children: [
                const Expanded(child: Text('Allow agents to control this app')),
                Switch(
                  key: const Key('agent-control'),
                  value: _agentControl,
                  onChanged: _busy ? null : _setAgentControl,
                ),
              ],
            ),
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
    final dim = enabled ? 1.0 : 0.45;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 1.5),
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
                  child: CategoryBadge(category: _category(fn)),
                ),
                const SizedBox(width: 8),
                Expanded(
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
                              child: Text(
                                alert.isEmpty ? _summary(line) : alert,
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: text.bodySmall?.copyWith(
                                  fontSize: 10.5,
                                  height: 1.15,
                                  color: alert.isEmpty
                                      ? scheme.onSurfaceVariant
                                      : scheme.error,
                                ),
                              ),
                            ),
                          ],
                        ),
                      ],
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
                _lineButton('Options', Icons.tune, () => _edit(line)),
              ],
            ),
          ),
        ),
      ),
    );
  }

  /// A small icon button for a stack line.
  Widget _lineButton(String tooltip, IconData icon, VoidCallback? onPressed) {
    return IconButton(
      tooltip: tooltip,
      onPressed: onPressed,
      icon: Icon(icon, size: 16),
      iconSize: 16,
      padding: EdgeInsets.zero,
      visualDensity: VisualDensity.compact,
      constraints: const BoxConstraints.tightFor(width: 26, height: 26),
      style: IconButton.styleFrom(
        tapTargetSize: MaterialTapTargetSize.shrinkWrap,
        minimumSize: const Size(26, 26),
        padding: EdgeInsets.zero,
      ),
    );
  }

  /// The group an operation belongs to, from the catalog.
  String? _category(String id) => _spec(id)?['category'] as String?;

  String _summary(Map<String, dynamic> line) {
    final params = line['params'];
    if (params is! Map || params.isEmpty) {
      return line['fn'] as String? ?? '';
    }
    return params.entries
        .map((entry) => '${entry.key} ${entry.value}')
        .join(', ');
  }

  /// The open image's file name, for the title above the preview.
  String? _imageName() {
    final path = _state['image'] as String?;
    if (path == null || path.isEmpty) {
      return null;
    }
    return path.split(RegExp(r'[\\/]')).last;
  }

  Widget _previewPane() {
    return ColoredBox(
      color: Theme.of(context).colorScheme.surfaceContainerHighest,
      child: Column(
        children: [
          _PathField(
            label: 'Image path',
            value: _state['image'] as String?,
            onChanged: (value) => _openImagePath(value),
          ),
          if (_preview == null)
            const Expanded(
              child: Center(
                child: Text('Open an image to preview the selected line.'),
              ),
            )
          else ...[
            if (_previewLabel != null)
              Padding(
                padding: const EdgeInsets.all(8),
                child: Text(
                  [?_imageName(), _previewLabel!].join(' · '),
                  key: const Key('preview-title'),
                ),
              ),
            Expanded(
              child: InteractiveViewer(
                minScale: 0.2,
                maxScale: 16,
                child: Center(child: Image.memory(_preview!)),
              ),
            ),
          ],
          if (_busy) const LinearProgressIndicator(),
        ],
      ),
    );
  }

  Widget _batchBar(String? block) {
    return Padding(
      padding: const EdgeInsets.all(8),
      child: Wrap(
        crossAxisAlignment: WrapCrossAlignment.center,
        spacing: 8,
        runSpacing: 8,
        children: [
          OutlinedButton(
            onPressed: () => _pickFolder(true),
            child: const Text('Input folder'),
          ),
          _PathField(
            label: 'Input path',
            value: _input,
            onChanged: (value) =>
                setState(() => _input = value.isEmpty ? null : value),
          ),
          OutlinedButton(
            onPressed: () => _pickFolder(false),
            child: const Text('Output folder'),
          ),
          _PathField(
            label: 'Output path',
            value: _output,
            onChanged: (value) =>
                setState(() => _output = value.isEmpty ? null : value),
          ),
          FilterChip(
            label: const Text('Subfolders'),
            selected: _recursive,
            onSelected: (value) => setState(() => _recursive = value),
          ),
          FilterChip(
            label: const Text('Dry run'),
            selected: _dryRun,
            onSelected: (value) => setState(() => _dryRun = value),
          ),
          FilledButton(
            key: const Key('run-batch'),
            onPressed: block == null && !_busy ? _run : null,
            child: Text(_dryRun ? 'Dry run' : 'Run'),
          ),
          if (_batchRunning)
            OutlinedButton(
              key: const Key('cancel-batch'),
              onPressed: _cancelBatch,
              child: const Text('Cancel'),
            ),
          if (_batchRunning && _batchProgress != null) Text(_batchProgress!),
          if (block != null && !_batchRunning) Text(block),
        ],
      ),
    );
  }
}

class _PathField extends StatefulWidget {
  const _PathField({required this.label, this.value, this.onChanged});

  final String label;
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
    if (next != oldWidget.value && next != null && next != _controller.text) {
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
      width: 280,
      child: TextField(
        controller: _controller,
        // Only what the user types is reported. A path filled in by a drop is not, so setting
        // the text during a rebuild cannot trigger another update.
        onChanged: (text) => widget.onChanged?.call(text.trim()),
        decoration: InputDecoration(labelText: widget.label, isDense: true),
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
  const _CatalogDialog({required this.catalog});

  final List<Map<String, dynamic>> catalog;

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
    return AlertDialog(
      title: const Text('Add operation'),
      content: SizedBox(
        width: 460,
        height: 460,
        child: Column(
          children: [
            TextField(
              key: const Key('catalog-search'),
              controller: _search,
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
                      label: Icon(
                        categoryStyle(group).icon,
                        size: 16,
                        color: categoryStyle(group).color,
                      ),
                      visualDensity: VisualDensity.compact,
                      selected: _group == group,
                      onSelected: (on) =>
                          setState(() => _group = on ? group : null),
                    ),
                  ),
              ],
            ),
            Expanded(
              child: ListView(
                children: [
                  for (final spec in matches)
                    ListTile(
                      dense: true,
                      visualDensity: VisualDensity.compact,
                      leading: CategoryBadge(
                        category: spec['category'] as String?,
                      ),
                      title: Text(
                        spec['name'] as String? ?? '',
                        style: const TextStyle(fontSize: 13),
                      ),
                      subtitle: Text(
                        '${spec['category']} · ${spec['id']}',
                        style: const TextStyle(fontSize: 11),
                      ),
                      onTap: () => Navigator.pop(context, spec['id'] as String),
                    ),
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
  const _OptionsDialog({required this.spec, required this.params});

  final Map<String, dynamic> spec;
  final Map<String, dynamic> params;

  @override
  State<_OptionsDialog> createState() => _OptionsDialogState();
}

class _OptionsDialogState extends State<_OptionsDialog> {
  late Map<String, dynamic> _values;
  String? _error;

  @override
  void initState() {
    super.initState();
    _values = Map<String, dynamic>.from(widget.params);
  }

  List<Map<String, dynamic>> get _params => _maps(widget.spec['params']);

  void _apply() {
    final next = <String, dynamic>{};
    for (final param in _params) {
      final key = param['key'] as String;
      final kind = param['kind'] as String? ?? 'string';
      final value = _values[key];
      if (kind == 'int') {
        final parsed = int.tryParse('$value');
        if (parsed == null) {
          setState(() => _error = '${param['label']} must be an integer.');
          return;
        }
        next[key] = parsed;
      } else if (kind == 'float' || kind == 'percent' || kind == 'angle') {
        final parsed = double.tryParse('$value');
        if (parsed == null) {
          setState(() => _error = '${param['label']} must be a number.');
          return;
        }
        next[key] = parsed;
      } else if (kind == 'rect' ||
          kind == 'point' ||
          kind == 'size' ||
          kind == 'range') {
        if (value is! List ||
            value.any((item) => double.tryParse('$item') == null)) {
          setState(() => _error = '${param['label']} needs numbers.');
          return;
        }
        next[key] = value.map((item) => double.parse('$item')).toList();
      } else {
        next[key] = value;
      }
    }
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
                        ),
                        onChanged: (text) {
                          final next = List<Object?>.from(numbers);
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
      decoration: InputDecoration(labelText: label),
      onChanged: (text) => _values[key] = text,
    );
  }
}
