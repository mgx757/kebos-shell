// Runs the #[ignore] soak test and prints only its summary.
//   npm run soak -- --hours N [--warmup-minutes 30]
// The samples go to test-results/soak-<time>.csv. Exits non-zero if handles,
// threads or memory keep growing after the warm-up, or if the run can't tell.
import { spawn } from 'node:child_process';
import path from 'node:path';
import readline from 'node:readline';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const option = (name, fallback) => {
  const index = args.indexOf(`--${name}`);
  return index >= 0 ? args[index + 1] : fallback;
};
const hours = Number(option('hours', '1'));
const warmUp = Number(option('warmup-minutes', '30'));
if (!(hours > 0) || !(warmUp >= 0)) {
  console.error('usage: npm run soak -- --hours N [--warmup-minutes M]');
  process.exit(2);
}

const stamp = new Date()
  .toISOString()
  .slice(0, 19)
  .replace(/[-:]/g, '')
  .replace('T', '-');
const child = spawn(
  'cargo',
  [
    'test',
    '--manifest-path',
    path.join(root, 'src-tauri', 'Cargo.toml'),
    'soak_engine',
    '--',
    '--ignored',
    '--test-threads=1',
    '--nocapture',
  ],
  {
    cwd: root,
    shell: true,
    env: {
      ...process.env,
      OLUZA_SOAK_HOURS: String(hours),
      OLUZA_SOAK_WARMUP_MINUTES: String(warmUp),
      OLUZA_SOAK_STAMP: stamp,
    },
  },
);
const show = /^SOAK_|^error|panicked|could not compile/;
for (const stream of [child.stdout, child.stderr]) {
  readline.createInterface({ input: stream }).on('line', (line) => {
    if (show.test(line)) console.log(line);
  });
}
child.on('close', (code) => process.exit(code ?? 1));
