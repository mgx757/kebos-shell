// Prints a Markdown table of benchmark medians from one or more result files.
//   node scripts/bench-table.mjs docs/bench/baseline-v0.2.1.json [docs/bench/v0.2.2.json]
import { readFile } from 'node:fs/promises';
import path from 'node:path';

const files = process.argv.slice(2);
const results = await Promise.all(
  files.map(async (file) => JSON.parse(await readFile(file, 'utf8'))),
);
const rows = [
  [
    'Engine: 100 MiB printed, until the last byte',
    'core.throughput.totalMs',
    's',
    1000,
  ],
  ['Engine: throughput', 'core.throughput.mibPerSecond', 'MiB/s', 1],
  ['20 sessions started in a row', 'core.spawn.totalMs', 'ms', 1],
  [
    'Mean time a shell ran outside its job',
    'core.spawn.meanOutsideJobMs',
    'ms',
    1,
  ],
  [
    'Worst time a shell ran outside its job',
    'core.spawn.maxOutsideJobMs',
    'ms',
    1,
  ],
  [
    'Console hosts left by the 20-session start',
    'core.spawn.leakedHosts',
    '',
    1,
  ],
  [
    'Console hosts left after 50 quick sessions',
    'core.orphans.orphanedHosts',
    '',
    1,
  ],
  [
    'UI: 100 MiB printed, until the last byte is rendered',
    'ui.renderMs',
    's',
    1000,
  ],
  ['UI: longest gap between animation frames', 'ui.maxFrameGapMs', 'ms', 1],
  ['UI: app process peak working set', 'ui.appPeakWorkingSetMiB', 'MiB', 1],
  ['UI: whole tree peak working set', 'ui.treePeakWorkingSetMiB', 'MiB', 1],
  ['UI: app process CPU (share of the machine)', 'ui.appCpuPercent', '%', 1],
  ['UI: whole tree CPU (share of the machine)', 'ui.treeCpuPercent', '%', 1],
  [
    'Monitor CPU with 10 projects (share of the machine)',
    'core.monitor.cpuPercentOfMachine',
    '%',
    1,
  ],
];
const get = (object, key) =>
  key.split('.').reduce((value, part) => value?.[part], object);
const format = (value, scale) =>
  value === undefined || value === null
    ? '—'
    : (value / scale).toLocaleString('en-US', {
        maximumFractionDigits:
          value / scale >= 100 ? 0 : value / scale >= 10 ? 1 : 2,
      });
const names = files.map((file) => path.basename(file, '.json'));
const header = ['Median of 3 runs', ...names];
if (files.length === 2) header.push('Change');
console.log(`| ${header.join(' | ')} |`);
console.log(`| ${header.map(() => '---').join(' | ')} |`);
for (const [label, key, unit, scale] of rows) {
  const values = results.map((result) => get(result, key));
  if (values.every((value) => value === undefined)) continue;
  const cells = values.map((value) =>
    value === undefined
      ? '—'
      : `${format(value, scale)}${unit ? ` ${unit}` : ''}`,
  );
  if (files.length === 2) {
    const [before, after] = values;
    cells.push(
      typeof before === 'number' && typeof after === 'number' && before !== 0
        ? `${after > before ? '+' : ''}${(((after - before) / before) * 100).toFixed(0)}%`
        : '—',
    );
  }
  console.log(`| ${label} | ${cells.join(' | ')} |`);
}
