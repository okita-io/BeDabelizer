import 'dart:async';

import 'package:bedabelizer/engine.dart';
import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

/// Settings: optional components to download, each behind its license, and how the
/// background-removal model runs.
///
/// Nothing is downloaded until the user reads and accepts the component's license. The
/// engine does the downloading and checks every file against a pinned checksum.
class SettingsDialog extends StatefulWidget {
  const SettingsDialog({
    required this.engine,
    this.agentControl,
    this.onAgentControl,
    super.key,
  });

  final Engine engine;

  /// Whether agents may control the app, and the socket they use. Null hides the
  /// switch (for a dialog opened without a window behind it).
  final ValueListenable<({bool on, String? socket})>? agentControl;

  /// Turns agent control on or off. The switch itself is unchanged from the old toolbar.
  final Future<void> Function(bool on)? onAgentControl;

  @override
  State<SettingsDialog> createState() => _SettingsDialogState();
}

class _SettingsDialogState extends State<SettingsDialog> {
  Map<String, dynamic>? _status;
  String? _error;
  Timer? _poll;
  final ScrollController _scroll = ScrollController();

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  @override
  void dispose() {
    _poll?.cancel();
    _scroll.dispose();
    super.dispose();
  }

  Widget _agentSection(
    ValueListenable<({bool on, String? socket})> control,
  ) => ValueListenableBuilder(
    valueListenable: control,
    builder: (context, value, _) => SwitchListTile(
      key: const Key('agent-control'),
      contentPadding: EdgeInsets.zero,
      title: const Text('Allow agents to control this app'),
      subtitle: Text(
        value.on
            ? 'On. The command line and AI agents can edit this window. Socket: ${value.socket ?? ''}'
            : 'Off. Turn on to let the command line and AI agents edit this window.',
      ),
      secondary: const Icon(Icons.smart_toy_outlined),
      value: value.on,
      onChanged: widget.onAgentControl == null
          ? null
          : (on) => unawaited(widget.onAgentControl!(on)),
    ),
  );

  List<Map<String, dynamic>> _list(Object? value) => [
    if (value is List)
      for (final item in value)
        if (item is Map<String, dynamic>) item,
  ];

  bool get _checking => (_status?['check'] as Map?)?['running'] == true;

  bool get _downloading =>
      _checking ||
      _list(_status?['components'])
          .any((c) => (c['progress'] as Map?)?['running'] == true);

  Future<void> _apply(Map<String, dynamic> reply) async {
    if (!mounted) {
      return;
    }
    setState(() {
      if (reply['ok'] == true) {
        _status = reply;
        _error = null;
      } else {
        _error = reply['message'] as String? ?? 'The engine call failed.';
      }
    });
    _poll?.cancel();
    if (_downloading) {
      _poll = Timer(
        const Duration(milliseconds: 400),
        () => unawaited(_load()),
      );
    }
  }

  Future<void> _load() async =>
      _apply(await widget.engine.call({'op': 'components'}));

  Future<void> _install(Map<String, dynamic> component) async {
    var accept = component['accepted'] == true;
    if (!accept) {
      accept = await _showLicense(component, asking: true) ?? false;
      if (!accept) {
        return;
      }
    }
    await _apply(
      await widget.engine.call({
        'op': 'component_install',
        'id': component['id'],
        'accept_license': true,
      }),
    );
  }

  /// Looks up the latest pinned version of each installed model. Downloads nothing.
  Future<void> _check() async =>
      _apply(await widget.engine.call({'op': 'components_check'}));

  /// Installs the newer version found by the check. Runs only from the Update button.
  Future<void> _update(Map<String, dynamic> component) async => _apply(
    await widget.engine.call({'op': 'component_update', 'id': component['id']}),
  );

  /// `v09f741b` for a model revision, `1.32` for a runtime release.
  String _versionLabel(String id, Object? version) {
    final text = '$version';
    if (id == 'onnxruntime') {
      return text.endsWith('.0') ? text.substring(0, text.length - 2) : text;
    }
    return 'v$text';
  }

  Widget _checkRow(Map<String, dynamic> status) {
    final check = status['check'] as Map? ?? const {};
    final running = check['running'] == true;
    final error = check['error'] as String?;
    final updates = _list(status['components'])
        .where((component) => component['update'] != null)
        .length;
    final String line;
    if (running) {
      line = 'Looking up the latest versions…';
    } else if (check['done'] != true) {
      line = 'Looks up the latest pinned version of each installed model and of ONNX Runtime. Nothing is downloaded until you press Update.';
    } else if (error != null) {
      line = error;
    } else if (updates == 0) {
      line = 'Everything installed is the latest version.';
    } else {
      line =
          '$updates update${updates == 1 ? '' : 's'} found. Nothing is downloaded until you press Update.';
    }
    return Padding(
      padding: const EdgeInsets.only(top: 8),
      child: Row(
        children: [
          OutlinedButton.icon(
            key: const Key('check-models'),
            onPressed: running ? null : () => unawaited(_check()),
            icon: running
                ? const SizedBox(
                    width: 14,
                    height: 14,
                    child: CircularProgressIndicator(strokeWidth: 2),
                  )
                : const Icon(Icons.manage_search, size: 18),
            label: const Text('Check for models'),
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Text(
              line,
              key: const Key('check-models-status'),
              style: error != null && !running
                  ? TextStyle(
                      color: Theme.of(context).colorScheme.error,
                      fontSize: 12,
                    )
                  : Theme.of(context).textTheme.bodySmall,
            ),
          ),
        ],
      ),
    );
  }

  Future<bool?> _showLicense(
    Map<String, dynamic> component, {
    required bool asking,
  }) {
    return showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text('${component['name']} · ${component['license']} license'),
        content: SizedBox(
          width: 560,
          height: 360,
          child: SingleChildScrollView(
            child: SelectableText(
              component['license_text'] as String? ?? '',
              key: const Key('license-text'),
              style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
            ),
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: Text(asking ? 'Cancel' : 'Close'),
          ),
          if (asking)
            FilledButton(
              key: const Key('accept-license'),
              onPressed: () => Navigator.pop(context, true),
              child: Text(
                'Accept and download ${_megabytes(component['download_bytes'])}',
              ),
            ),
        ],
      ),
    );
  }

  String _megabytes(Object? bytes) {
    final value = bytes is num ? bytes / 1e6 : 0;
    return value >= 1000
        ? '${(value / 1000).toStringAsFixed(1)} GB'
        : '${value.round()} MB';
  }

  Widget _component(Map<String, dynamic> component) {
    final id = component['id'] as String;
    final progress = component['progress'] as Map?;
    final running = progress?['running'] == true;
    final failed = progress?['error'] as String?;
    final installed = component['installed'] == true;
    final unavailable = component['unavailable'] as String?;
    Widget action;
    if (running) {
      action = TextButton(
        key: Key('cancel-$id'),
        onPressed: () async => _apply(
          await widget.engine.call({'op': 'component_cancel', 'id': id}),
        ),
        child: const Text('Cancel'),
      );
    } else if (installed) {
      final update = component['update'] as Map?;
      final remove = OutlinedButton(
        key: Key('remove-$id'),
        onPressed: () async => _apply(
          await widget.engine.call({'op': 'component_remove', 'id': id}),
        ),
        child: const Text('Remove'),
      );
      action = update == null
          ? remove
          : Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                FilledButton(
                  key: Key('update-$id'),
                  onPressed: () => unawaited(_update(component)),
                  child: Text(
                    'Update -> ${_versionLabel(id, update['version'])}',
                  ),
                ),
                const SizedBox(width: 6),
                remove,
              ],
            );
    } else {
      action = FilledButton.tonal(
        key: Key('download-$id'),
        onPressed: unavailable == null ? () => _install(component) : null,
        child: Text('Download ${_megabytes(component['download_bytes'])}'),
      );
    }
    final done = (progress?['done'] as num?)?.toDouble() ?? 0;
    final total = (progress?['total'] as num?)?.toDouble() ?? 0;
    return Padding(
      key: Key('component-$id'),
      padding: const EdgeInsets.symmetric(vertical: 6),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(
                installed ? Icons.check_circle : Icons.download_outlined,
                size: 18,
                color: installed ? Colors.green : null,
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  component['name'] as String? ?? id,
                  style: const TextStyle(fontWeight: FontWeight.w600),
                ),
              ),
              Flexible(
                child: TextButton(
                  key: Key('license-$id'),
                  onPressed: () => _showLicense(component, asking: false),
                  child: Text(
                    '${component['license']} license',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
              ),
              const SizedBox(width: 8),
              action,
            ],
          ),
          Padding(
            padding: const EdgeInsets.only(left: 26),
            child: Text(
              [
                component['description'] as String? ?? '',
                if (installed) 'Uses ${_megabytes(component['disk_bytes'])}.',
                if (installed && component['group'] != 'Video')
                  'Version ${component['version']}.',
                ?unavailable,
              ].join(' '),
              style: Theme.of(context).textTheme.bodySmall,
            ),
          ),
          if (running)
            Padding(
              padding: const EdgeInsets.fromLTRB(26, 6, 0, 0),
              child: LinearProgressIndicator(
                key: Key('progress-$id'),
                value: total > 0 ? (done / total).clamp(0.0, 1.0) : null,
              ),
            ),
          if (failed != null && !running && !installed)
            Padding(
              padding: const EdgeInsets.fromLTRB(26, 4, 0, 0),
              child: Text(
                failed,
                key: Key('error-$id'),
                style: TextStyle(color: Theme.of(context).colorScheme.error),
              ),
            ),
        ],
      ),
    );
  }

  Widget _planned(Map<String, dynamic> tool) {
    return ListTile(
      key: Key('planned-${tool['id']}'),
      dense: true,
      contentPadding: EdgeInsets.zero,
      leading: const Icon(Icons.schedule, size: 18),
      title: Text('${tool['name']} · ${tool['license']}'),
      subtitle: Text(tool['reason'] as String? ?? ''),
      trailing: const FilledButton.tonal(
        onPressed: null,
        child: Text('Not available yet'),
      ),
    );
  }

  /// The GPU switch, which GPU was found, and the operations it speeds up.
  Widget _gpuSection(Map<String, dynamic> gpu) {
    final theme = Theme.of(context);
    final available = gpu['available'] == true;
    final operations = _list(gpu['operations']);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text('Processing', style: theme.textTheme.titleMedium),
        SwitchListTile(
          key: const Key('gpu'),
          contentPadding: EdgeInsets.zero,
          title: const Text('Enable GPU'),
          subtitle: Text(
            available
                ? 'Runs the operations below on ${gpu['adapter']} (${gpu['backend']}). Images under 512 × 512 and anything the GPU cannot take stay on the CPU. Results can differ from the CPU by one level in places.'
                : 'Not available: ${gpu['reason']}',
            key: const Key('gpu-status'),
          ),
          value: available && gpu['enabled'] == true,
          onChanged: available
              ? (on) async => _apply(
                  await widget.engine.call({
                    'op': 'components_settings',
                    'gpu': on,
                  }),
                )
              : null,
        ),
        Text('GPU-enabled operations', style: theme.textTheme.titleSmall),
        const SizedBox(height: 6),
        Wrap(
          spacing: 6,
          runSpacing: 6,
          children: [
            for (final op in operations)
              // A plain tag, not a chip: there is nothing to click.
              Container(
                key: Key('gpu-op-${op['id']}'),
                padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
                decoration: BoxDecoration(
                  color: theme.colorScheme.surfaceContainerHighest,
                  borderRadius: BorderRadius.circular(4),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Icon(
                      Icons.memory,
                      size: 14,
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                    const SizedBox(width: 4),
                    Text(
                      op['name'] as String? ?? '${op['id']}',
                      style: theme.textTheme.bodySmall,
                    ),
                  ],
                ),
              ),
          ],
        ),
      ],
    );
  }

  /// What Restore / upscale does, which model Auto uses, and the size limit as it stands now.
  String _restorationIntro(Map<String, dynamic> status) {
    final restoration = status['restoration'] as Map? ?? const {};
    final limits = (restoration['limits'] as List? ?? const [])
        .whereType<Map>()
        .map((l) => '${l['max_megapixels']} MP at ${l['scale']}x')
        .join(' and ');
    final available = (status['available_memory_bytes'] as num?)?.toDouble();
    final memory = available == null
        ? ''
        : '${(available / (1 << 30)).toStringAsFixed(1)} GB of memory is free right now';
    return 'Adds Restore / upscale (AI) to the Filters group, which makes a picture 2 or 4 times larger and cleans up noise and compression. It runs on this computer and needs ONNX Runtime and at least one model. '
        'Auto uses Real-ESRGAN (photographs) at 4x when it is downloaded, and Real-CUGAN (anime and line art) otherwise; pick Real-CUGAN yourself for anime. Auto never uses a model with restricted licence terms. '
        'Large pictures are slow and are cut into tiles. '
        'Size limit: the result has to fit in the memory that is free when the job runs, so there is no fixed megapixel cap. The limit comes from that memory, the scale and the tile size, and a bigger job is refused with a message that names the sizes. '
        '${memory.isEmpty ? '' : '$memory, which allows about ${limits.isEmpty ? 'a limited size' : limits} (at the largest tile that fits).'}';
  }

  @override
  Widget build(BuildContext context) {
    final status = _status;
    final theme = Theme.of(context);
    final memory = (status?['memory_bytes'] as num?)?.toDouble();
    return AlertDialog(
      // A close button in the corner, as well as Done, Escape and a click outside.
      title: Row(
        children: [
          const Expanded(child: Text('Settings')),
          IconButton(
            key: const Key('settings-close'),
            tooltip: 'Close (Esc)',
            onPressed: () => Navigator.pop(context),
            icon: const Icon(Icons.close),
          ),
        ],
      ),
      content: SizedBox(
        width: 680,
        child: status == null
            ? Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  // The agent switch does not depend on the component list loading.
                  if (widget.agentControl != null)
                    _agentSection(widget.agentControl!),
                  Center(
                    child: _error == null
                        ? const CircularProgressIndicator()
                        : Text(_error!),
                  ),
                ],
              )
            // The scrollbar is always drawn, so a dialog taller than the window shows
            // that there is more below.
            : Scrollbar(
                key: const Key('settings-scrollbar'),
                controller: _scroll,
                thumbVisibility: true,
                child: SingleChildScrollView(
                  controller: _scroll,
                  padding: const EdgeInsets.only(right: 16),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      if (widget.agentControl != null) ...[
                        _agentSection(widget.agentControl!),
                        const Divider(height: 24),
                      ],
                      if (status['gpu'] is Map) ...[
                        _gpuSection(status['gpu'] as Map<String, dynamic>),
                        const Divider(height: 24),
                      ],
                      Text(
                        'Optional components',
                        style: theme.textTheme.titleMedium,
                      ),
                      const SizedBox(height: 4),
                      Text(
                        'Nothing is downloaded until you accept its license. Files are checked against a fixed checksum and kept in ${status['folder']}.',
                        style: theme.textTheme.bodySmall,
                      ),
                      _checkRow(status),
                      if (_error != null)
                        Padding(
                          padding: const EdgeInsets.only(top: 8),
                          child: Text(
                            _error!,
                            key: const Key('settings-error'),
                            style: TextStyle(color: theme.colorScheme.error),
                          ),
                        ),
                      const SizedBox(height: 12),
                      Text(
                        'Background removal',
                        style: theme.textTheme.titleSmall,
                      ),
                      Text(
                        'Adds Select subject (AI) and Remove background (AI) to the Selection group. They run on this computer and need ONNX Runtime and at least one model.'
                        '${memory == null ? '' : ' This computer has ${(memory / (1 << 30)).round()} GB of memory; Auto uses BiRefNet from 16 GB and BiRefNet Lite below that, and never BEN3.'}',
                        style: theme.textTheme.bodySmall,
                      ),
                      for (final component in _list(status['components']).where(
                        (component) =>
                            component['group'] != 'Video' &&
                            component['group'] != 'Image restoration',
                      ))
                        _component(component),
                      const SizedBox(height: 12),
                      Text(
                        'Image restoration',
                        style: theme.textTheme.titleSmall,
                      ),
                      Text(
                        _restorationIntro(status),
                        key: const Key('restoration-intro'),
                        style: theme.textTheme.bodySmall,
                      ),
                      for (final component in _list(status['components']).where(
                        (component) =>
                            component['group'] == 'Image restoration',
                      ))
                        _component(component),
                      if (status['coreml_supported'] == true)
                        SwitchListTile(
                          key: const Key('coreml'),
                          contentPadding: EdgeInsets.zero,
                          title: const Text('Use the Neural Engine (Core ML)'),
                          subtitle: const Text(
                            'For background removal and image restoration. Off by default. Core ML can be faster on Apple silicon, but it compiles the model each time the model loads, which can take minutes for the large background models. Off runs on the CPU, which always works. Included with ONNX Runtime, so there is nothing more to download.',
                          ),
                          value: status['coreml'] == true,
                          onChanged: (on) async => _apply(
                            await widget.engine.call({
                              'op': 'components_settings',
                              'coreml': on,
                            }),
                          ),
                        ),
                      const Divider(height: 24),
                      Text('Other tools', style: theme.textTheme.titleSmall),
                      const SizedBox(height: 4),
                      Text(
                        'ffmpeg is required to read a video file. ImageMagick and OpenCV are not installed from here.',
                        style: theme.textTheme.bodySmall,
                      ),
                      for (final component in _list(
                        status['components'],
                      ).where((component) => component['group'] == 'Video'))
                        _component(component),
                      for (final tool in _list(status['planned']))
                        _planned(tool),
                    ],
                  ),
                ),
              ),
      ),
      actions: [
        TextButton(
          key: const Key('settings-done'),
          onPressed: () => Navigator.pop(context),
          child: Text(_downloading ? 'Close (downloads continue)' : 'Done'),
        ),
      ],
    );
  }
}
