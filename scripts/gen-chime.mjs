// Writes public/chime.wav: a soft two-note chime (8-bit mono, 11 025 Hz,
// about 0.35 s, under 4 KB), generated here so it carries no licence.
import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const rate = 11025;
const seconds = 0.35;
const count = Math.round(rate * seconds);
const samples = new Uint8Array(count);
// E6 then A6, each with a quick attack and an exponential fade.
const notes = [
  { freq: 1318.5, start: 0, gain: 0.45 },
  { freq: 1760.0, start: 0.09, gain: 0.4 },
];
for (let i = 0; i < count; i++) {
  const t = i / rate;
  let value = 0;
  for (const note of notes) {
    const local = t - note.start;
    if (local < 0) continue;
    const attack = Math.min(1, local / 0.005);
    const fade = Math.exp(-local * 14);
    value +=
      note.gain * attack * fade * Math.sin(2 * Math.PI * note.freq * local);
  }
  samples[i] = Math.max(0, Math.min(255, Math.round(128 + value * 127)));
}

const header = Buffer.alloc(44);
header.write('RIFF', 0);
header.writeUInt32LE(36 + count, 4);
header.write('WAVE', 8);
header.write('fmt ', 12);
header.writeUInt32LE(16, 16); // PCM chunk size
header.writeUInt16LE(1, 20); // PCM
header.writeUInt16LE(1, 22); // mono
header.writeUInt32LE(rate, 24);
header.writeUInt32LE(rate, 28); // bytes per second
header.writeUInt16LE(1, 32); // block align
header.writeUInt16LE(8, 34); // bits per sample
header.write('data', 36);
header.writeUInt32LE(count, 40);

const out = fileURLToPath(new URL('../public/chime.wav', import.meta.url));
writeFileSync(out, Buffer.concat([header, Buffer.from(samples)]));
console.log(`wrote ${out} (${44 + count} bytes)`);
