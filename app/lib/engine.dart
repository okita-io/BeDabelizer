import 'dart:convert';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';

import 'package:ffi/ffi.dart';

/// One JSON call into the engine. The desktop app and the widget tests share this.
abstract class Engine {
  Future<Map<String, dynamic>> call(Map<String, dynamic> request);
}

/// In-process call into `libbedabelizer_bridge`. No socket and no port.
///
/// By default each call runs on a short-lived worker isolate, so a long preview or
/// batch never blocks the UI thread. The engine keeps its document in the process, so
/// every isolate talks to the same session. Pass `background: false` to call on the
/// current isolate, which tests that run under a fake clock need.
class FfiEngine implements Engine {
  FfiEngine({this.background = true});

  final bool background;
  String? _path;

  @override
  Future<Map<String, dynamic>> call(Map<String, dynamic> request) async {
    final path = _path ??= _libraryPath();
    if (path == null) {
      throw StateError(
        'Could not find $_libraryName. Build it with cargo build -p bedabelizer-bridge.',
      );
    }
    final json = jsonEncode(request);
    final text = background
        ? await Isolate.run(() => _callNative(path, json))
        : _callNative(path, json);
    final decoded = jsonDecode(text);
    if (decoded is! Map<String, dynamic>) {
      return {'ok': false, 'message': 'the engine returned a non-object'};
    }
    return decoded;
  }
}

/// One synchronous call into the native library. Safe to run on any isolate.
String _callNative(String libraryPath, String request) {
  final library = DynamicLibrary.open(libraryPath);
  final call = library
      .lookupFunction<
        Pointer<Utf8> Function(Pointer<Utf8>),
        Pointer<Utf8> Function(Pointer<Utf8>)
      >('bd_call');
  final free = library
      .lookupFunction<
        Void Function(Pointer<Utf8>),
        void Function(Pointer<Utf8>)
      >('bd_free');
  final requestPtr = request.toNativeUtf8();
  try {
    final responsePtr = call(requestPtr);
    try {
      return responsePtr.toDartString();
    } finally {
      free(responsePtr);
    }
  } finally {
    malloc.free(requestPtr);
  }
}

String get _libraryName {
  if (Platform.isWindows) {
    return 'bedabelizer_bridge.dll';
  }
  if (Platform.isMacOS) {
    return 'libbedabelizer_bridge.dylib';
  }
  return 'libbedabelizer_bridge.so';
}

String? _libraryPath() {
  final candidates = <String>[
    ?Platform.environment['BEDABELIZER_BRIDGE'],
    '${File(Platform.resolvedExecutable).parent.path}/$_libraryName',
  ];
  var dir = Directory.current;
  for (var depth = 0; depth < 6; depth++) {
    candidates.add('${dir.path}/engine/target/debug/$_libraryName');
    candidates.add('${dir.path}/../engine/target/debug/$_libraryName');
    final parent = dir.parent;
    if (parent.path == dir.path) {
      break;
    }
    dir = parent;
  }
  for (final candidate in candidates) {
    if (File(candidate).existsSync()) {
      return candidate;
    }
  }
  return null;
}
