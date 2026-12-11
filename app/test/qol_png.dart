import 'dart:io';
import 'dart:typed_data';

/// A flat-colour PNG for the QoL widget tests.
List<int> qolPng(int width, int height, List<int> rgb) {
  final raw = BytesBuilder();
  for (var y = 0; y < height; y++) {
    raw.addByte(0);
    for (var x = 0; x < width; x++) {
      raw.add(rgb);
    }
  }
  final compressed = ZLibEncoder().convert(raw.toBytes());
  final bytes = BytesBuilder();
  bytes.add([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  bytes.add(
    _qolChunk('IHDR', [..._qolU32(width), ..._qolU32(height), 8, 2, 0, 0, 0]),
  );
  bytes.add(_qolChunk('IDAT', compressed));
  bytes.add(_qolChunk('IEND', const []));
  return bytes.toBytes();
}

List<int> _qolChunk(String tag, List<int> data) {
  final type = tag.codeUnits;
  return [
    ..._qolU32(data.length),
    ...type,
    ...data,
    ..._qolU32(_qolCrc([...type, ...data])),
  ];
}

List<int> _qolU32(int value) => [
  (value >> 24) & 0xff,
  (value >> 16) & 0xff,
  (value >> 8) & 0xff,
  value & 0xff,
];

int _qolCrc(List<int> data) {
  var crc = 0xffffffff;
  for (final byte in data) {
    crc ^= byte;
    for (var bit = 0; bit < 8; bit++) {
      crc =
          ((crc & 1) != 0 ? (0xedb88320 ^ (crc >> 1)) : (crc >> 1)) &
          0xffffffff;
    }
  }
  return (crc ^ 0xffffffff) & 0xffffffff;
}
