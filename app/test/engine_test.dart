import 'package:bedabelizer/engine.dart';
import 'package:flutter_test/flutter_test.dart';

/// The real engine, called the way the window calls it: each call on its own isolate.
void main() {
  test('a background call reaches the engine and returns its reply', () async {
    final engine = FfiEngine();
    final reply = await engine.call({'op': 'info'});
    expect(reply['ok'], isTrue);
    expect(reply['app'], 'BeDabelizer');
    expect(reply['version'], isA<String>());
  });

  test('a call that waits does not block another call, and wakes when the document changes', () async {
    final engine = FfiEngine();
    final start = await engine.call({'op': 'state'});
    final since = (start['rev'] as num).toInt();

    // This call parks inside the engine until the document changes.
    final waiting = engine.call({
      'op': 'wait_change',
      'since': since,
      'timeout_ms': 20000,
    });

    // While it is parked, another call goes straight through and makes the change.
    final inserted = await engine.call({'op': 'insert', 'fn': 'flip_h'});
    expect(inserted['ok'], isTrue);

    final woke = await waiting.timeout(const Duration(seconds: 10));
    expect(woke['changed'], isTrue);
    expect((woke['rev'] as num).toInt(), greaterThan(since));

    await engine.call({'op': 'new'});
  });

  test(
    'progress and cancel calls are answered while no batch is running',
    () async {
      final engine = FfiEngine();
      final progress = await engine.call({'op': 'batch_progress'});
      expect(progress['batch']['running'], isFalse);
      expect((await engine.call({'op': 'batch_cancel'}))['ok'], isTrue);
    },
  );

  test(
    'an unknown call comes back as an error reply, not an exception',
    () async {
      final reply = await FfiEngine().call({'op': 'no_such_call'});
      expect(reply['ok'], isFalse);
      expect(reply['code'], 'E_USAGE');
    },
  );
}
