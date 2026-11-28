import 'dart:convert';
import 'dart:ffi';
import 'dart:io';

import 'package:ffi/ffi.dart';

/// One JSON call into the engine. The desktop app and the widget tests share this.
abstract class Engine {
  Future<Map<String, dynamic>> call(Map<String, dynamic> request);
}

/// In-process call into `libbedabelizer_bridge`. No socket and no port.
class FfiEngine implements Engine {
  DynamicLibrary? _library;
  Pointer<Utf8> Function(Pointer<Utf8>)? _call;
  void Function(Pointer<Utf8>)? _free;

  @override
  Future<Map<String, dynamic>> call(Map<String, dynamic> request) async {
    _ensure();
    final requestPtr = jsonEncode(request).toNativeUtf8();
    final responsePtr = _call!(requestPtr);
    malloc.free(requestPtr);
    final text = responsePtr.toDartString();
    _free!(responsePtr);
    final decoded = jsonDecode(text);
    if (decoded is! Map<String, dynamic>) {
      return {'ok': false, 'message': 'the engine returned a non-object'};
    }
    return decoded;
  }

  void _ensure() {
    if (_library != null) {
      return;
    }
    final path = _libraryPath();
    if (path == null) {
      throw StateError(
        'Could not find libbedabelizer_bridge. Build it with cargo build -p bedabelizer-bridge.',
      );
    }
    final library = DynamicLibrary.open(path);
    _call = library.lookupFunction<Pointer<Utf8> Function(Pointer<Utf8>), Pointer<Utf8> Function(Pointer<Utf8>)>(
      'bd_call',
    );
    _free = library.lookupFunction<Void Function(Pointer<Utf8>), void Function(Pointer<Utf8>)>(
      'bd_free',
    );
    _library = library;
  }
}

String? _libraryPath() {
  final candidates = <String>[
    ?Platform.environment['BEDABELIZER_BRIDGE'],
    '${File(Platform.resolvedExecutable).parent.path}/libbedabelizer_bridge.dylib',
  ];
  var dir = Directory.current;
  for (var depth = 0; depth < 6; depth++) {
    candidates.add('${dir.path}/engine/target/debug/libbedabelizer_bridge.dylib');
    candidates.add('${dir.path}/../engine/target/debug/libbedabelizer_bridge.dylib');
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
