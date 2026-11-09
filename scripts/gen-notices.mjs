// Writes src/THIRD-PARTY-NOTICES.txt: the libraries the app ships (npm packages
// the web view bundles, and Rust crates in the normal dependency graph), each
// with its version and license, followed by the license texts, so the notice
// ships with the app as some licenses require. Run by `npm run build`.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const readJson = (path) => JSON.parse(readFileSync(path, 'utf8'));

const licenseText = (dir) => {
  const file = readdirSync(dir).find((name) =>
    /^(licen[sc]e|copying|unlicense)(\.|$|-)/i.test(name),
  );
  return file ? readFileSync(join(dir, file), 'utf8').trim() : '';
};

const entries = [];

// npm: the direct dependencies and what they depend on.
const seen = new Set();
const walk = (name) => {
  if (seen.has(name)) return;
  seen.add(name);
  const dir = join(root, 'node_modules', name);
  if (!existsSync(join(dir, 'package.json'))) return;
  const pkg = readJson(join(dir, 'package.json'));
  const license =
    typeof pkg.license === 'string' ? pkg.license : 'See license text';
  entries.push({
    name,
    version: pkg.version,
    license,
    text: licenseText(dir),
  });
  Object.keys(pkg.dependencies ?? {}).forEach(walk);
};
Object.keys(readJson(join(root, 'package.json')).dependencies ?? {}).forEach(
  walk,
);

// Rust: crates reachable from the app through normal dependencies.
const metadata = JSON.parse(
  execFileSync(
    'cargo',
    [
      'metadata',
      '--format-version',
      '1',
      '--filter-platform',
      'x86_64-pc-windows-msvc',
      '--manifest-path',
      join(root, 'src-tauri', 'Cargo.toml'),
    ],
    { encoding: 'utf8', maxBuffer: 512 * 1024 * 1024 },
  ),
);
const nodes = new Map(metadata.resolve.nodes.map((n) => [n.id, n]));
const packages = new Map(metadata.packages.map((p) => [p.id, p]));
const reached = new Set();
const visit = (id) => {
  if (reached.has(id)) return;
  reached.add(id);
  for (const dep of nodes.get(id)?.deps ?? []) {
    if (dep.dep_kinds.some((k) => k.kind === null)) visit(dep.pkg);
  }
};
visit(metadata.resolve.root);
for (const id of reached) {
  if (id === metadata.resolve.root) continue;
  const pkg = packages.get(id);
  entries.push({
    name: pkg.name,
    version: pkg.version,
    license: pkg.license ?? 'See license text',
    text: licenseText(dirname(pkg.manifest_path)),
  });
}

entries.sort(
  (a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version),
);

// One copy of each distinct text, with the libraries that use it.
const groups = new Map();
for (const entry of entries) {
  const key = createHash('sha256').update(entry.text).digest('hex');
  if (!groups.has(key)) groups.set(key, { text: entry.text, entries: [] });
  groups.get(key).entries.push(entry);
}

const lines = [
  'OLUZA Shell: third-party notices',
  '',
  'OLUZA Shell includes the open-source software below. Each library keeps its own license.',
  '',
  '='.repeat(72),
  '',
];
for (const { text, entries: users } of groups.values()) {
  for (const e of users) lines.push(`${e.name} ${e.version} (${e.license})`);
  lines.push(
    '',
    text || 'See the library for its license.',
    '',
    '-'.repeat(72),
    '',
  );
}
writeFileSync(
  join(root, 'src', 'THIRD-PARTY-NOTICES.txt'),
  `${lines.join('\n')}\n`,
);
console.log(`${entries.length} libraries, ${groups.size} license texts`);
