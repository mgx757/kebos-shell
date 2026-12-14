// `npm run release`: the signed installer, its `.sig` and latest.json, in release\.
// The key stays outside the repo and its password only in the environment.
// Neither is printed. Notes come from CHANGELOG.md, or `-- --notes "text"`.
import { spawnSync } from 'node:child_process';
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
} from 'node:fs';
import { homedir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { assetName, manifest, notesFrom } from './release-manifest.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const key =
  process.env.OLUZA_SHELL_UPDATER_KEY ??
  path.join(homedir(), '.oluza', 'keys', 'oluza-shell-updater.key');

function stop(message) {
  console.error(message);
  process.exit(1);
}

const { version } = JSON.parse(
  readFileSync(path.join(root, 'package.json'), 'utf8'),
);
const flag = process.argv.indexOf('--notes');
const changelog = path.join(root, 'CHANGELOG.md');
const notes =
  (flag > 0 ? process.argv[flag + 1] : null) ??
  (existsSync(changelog)
    ? notesFrom(readFileSync(changelog, 'utf8'), version)
    : null);

if (!notes)
  stop(
    `No release notes: add a "## ${version}" section to CHANGELOG.md, or pass -- --notes "text".`,
  );
if (!existsSync(key)) stop(`The update-signing key is not at ${key}.`);
if (!process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD)
  stop('Set TAURI_SIGNING_PRIVATE_KEY_PASSWORD first.');

const build = spawnSync(
  'npx',
  ['tauri', 'build', '--config', 'src-tauri/tauri.release.conf.json'],
  {
    cwd: root,
    stdio: 'inherit',
    shell: true,
    env: {
      ...process.env,
      TAURI_SIGNING_PRIVATE_KEY: readFileSync(key, 'utf8').trim(),
    },
  },
);
if (build.status !== 0) stop('The build failed.');

const bundle = path.join(
  root,
  'src-tauri',
  'target',
  'release',
  'bundle',
  'nsis',
);
const installer = path.join(bundle, `OLUZA Shell_${version}_x64-setup.exe`);
if (!existsSync(`${installer}.sig`))
  stop(`The build made no signature for ${installer}.`);

const output = path.join(root, 'release');
mkdirSync(output, { recursive: true });
const name = assetName(version);
copyFileSync(installer, path.join(output, name));
copyFileSync(`${installer}.sig`, path.join(output, `${name}.sig`));
const signature = readFileSync(`${installer}.sig`, 'utf8').trim();
writeFileSync(
  path.join(output, 'latest.json'),
  `${JSON.stringify(manifest({ version, notes, signature, date: new Date() }), null, 2)}\n`,
);
console.log(`release\\${name}, its .sig and latest.json are ready.`);
