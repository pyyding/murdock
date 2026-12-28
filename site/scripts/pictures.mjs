export function pixelsOf(data) {
  if (data.toString('ascii', 0, 4) !== 'RIFF' || data.toString('ascii', 8, 12) !== 'WEBP') return null;
  const chunk = data.toString('ascii', 12, 16);
  if (chunk === 'VP8X') return { width: data.readUIntLE(24, 3) + 1, height: data.readUIntLE(27, 3) + 1 };
  if (chunk === 'VP8L') {
    const bits = data.readUInt32LE(21);
    return { width: (bits & 0x3fff) + 1, height: ((bits >> 14) & 0x3fff) + 1 };
  }
  if (chunk === 'VP8 ') return { width: data.readUInt16LE(26) & 0x3fff, height: data.readUInt16LE(28) & 0x3fff };
  return null;
}

export function pointsOf(data, name = 'a picture') {
  const px = pixelsOf(data);
  if (!px) throw new Error(`${name}: a docs picture is a WebP`);
  if (px.width % 2 || px.height % 2) {
    throw new Error(`${name} is ${px.width}×${px.height}: a docs picture is taken at twice the pixels, so both are even (scripts/docs-shots.sh)`);
  }
  return { width: px.width / 2, height: px.height / 2 };
}
