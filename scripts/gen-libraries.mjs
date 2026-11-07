// Writes src/libraries.generated.json: the open-source libraries the app ships,
// read from package.json / node_modules and `cargo metadata`. `npm run libraries`.
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';

const root = new URL('../', import.meta.url);
const read = (path) => JSON.parse(readFileSync(new URL(path, root), 'utf8'));

const npm = Object.keys(read('package.json').dependencies ?? {}).map((name) => {
  const { version, license } = read(`node_modules/${name}/package.json`);
  return { name, version, license: license ?? 'See package', kind: 'npm' };
});

const metadata = JSON.parse(
  execFileSync(
    'cargo',
    [
      'metadata',
      '--format-version',
      '1',
      '--manifest-path',
      new URL('src-tauri/Cargo.toml', root).pathname.replace(/^\/(\w:)/, '$1'),
    ],
    { encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 },
  ),
);
const own = metadata.packages.find((p) => p.id === metadata.resolve.root);
const rust = [
  ...new Set(
    own.dependencies.filter((d) => d.kind === null).map((d) => d.name),
  ),
].map((name) => {
  const crate = metadata.packages.find((p) => p.name === name);
  return {
    name,
    version: crate.version,
    license: crate.license ?? 'See crate',
    kind: 'rust',
  };
});

const byName = (a, b) => a.name.localeCompare(b.name);
const libraries = [...npm.sort(byName), ...rust.sort(byName)];
writeFileSync(
  new URL('src/libraries.generated.json', root),
  `${JSON.stringify(libraries, null, 2)}\n`,
);
console.log(`${npm.length} npm and ${rust.length} Rust libraries`);
