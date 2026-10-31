// Engine benchmarks without the UI: runs the #[ignore] tests in engine::bench
// three times and records the median of each figure.
//   node scripts/bench-core.mjs [--out docs/bench/file.json] [--runs 3] [--filter name]
import { spawnSync } from 'node:child_process';
import { readFile, writeFile, mkdir } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { summarize } from './bench-stats.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const option = (name, fallback) => {
  const index = args.indexOf(`--${name}`);
  return index >= 0 ? args[index + 1] : fallback;
};
const runs = Number(option('runs', '3'));
const out = option('out', null);
const filter = option('filter', 'engine::bench::');

const results = {};
for (let run = 1; run <= runs; run++) {
  console.log(`bench:core run ${run} of ${runs}`);
  const child = spawnSync(
    'cargo',
    [
      'test',
      '--manifest-path',
      path.join(root, 'src-tauri', 'Cargo.toml'),
      filter,
      '--',
      '--ignored',
      '--test-threads=1',
      '--nocapture',
    ],
    { cwd: root, encoding: 'utf8', shell: true, maxBuffer: 64 * 1024 * 1024 },
  );
  if (child.status !== 0) {
    console.error(child.stdout, child.stderr);
    process.exit(child.status ?? 1);
  }
  for (const line of child.stdout.split(/\r?\n/)) {
    const match = line.match(/BENCH_RESULT (\{.*\})/);
    if (!match) continue;
    const sample = JSON.parse(match[1]);
    console.log(`  ${line.trim()}`);
    (results[sample.bench] ??= []).push(sample);
  }
}
const summary = Object.fromEntries(
  Object.entries(results).map(([name, samples]) => [name, summarize(samples)]),
);
if (out) {
  const file = path.resolve(root, out);
  await mkdir(path.dirname(file), { recursive: true });
  const existing = await readFile(file, 'utf8')
    .then(JSON.parse)
    .catch(() => ({}));
  existing.core = { date: new Date().toISOString(), ...summary };
  await writeFile(file, JSON.stringify(existing, null, 2) + '\n');
  console.log(`wrote ${out}`);
} else console.log(JSON.stringify(summary, null, 2));
