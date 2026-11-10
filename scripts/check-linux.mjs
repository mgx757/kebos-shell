// `npm run check:linux`: `cargo check` of src-tauri for Linux, inside WSL Ubuntu.
// The repo is read through /mnt/<drive>; the build goes to Ubuntu's own home,
// never to /mnt. Only the `Ubuntu` distribution is used. When Rust or the
// WebKitGTK dev packages are missing, this prints the commands to install them
// (they need sudo, so the user runs them) and exits 0.
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const DISTRO = 'Ubuntu';
const TARGET_DIR = '$HOME/.cache/oluza-shell/target';
const PACKAGES = [
  'webkit2gtk-4.1',
  'javascriptcoregtk-4.1',
  'libsoup-3.0',
  'gtk+-3.0',
];
const INSTALL = [
  'sudo apt update',
  'sudo apt install -y build-essential curl pkg-config libssl-dev libgtk-3-dev \\',
  '  libwebkit2gtk-4.1-dev libjavascriptcoregtk-4.1-dev libsoup-3.0-dev \\',
  '  librsvg2-dev libayatana-appindicator3-dev',
  "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal",
];

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

/** Runs `script` with sh in Ubuntu, with cargo on PATH if rustup installed it. */
function inUbuntu(script, inherit = false) {
  return spawnSync(
    'wsl.exe',
    [
      '-d',
      DISTRO,
      '--',
      'sh',
      '-c',
      `[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"; ${script}`,
    ],
    { encoding: 'utf8', stdio: inherit ? 'inherit' : 'pipe' },
  );
}

const probe = inUbuntu('echo ok');
if (probe.status !== 0 || !probe.stdout.includes('ok')) {
  console.log(
    `check:linux skipped: WSL distribution "${DISTRO}" is not available.`,
  );
  process.exit(0);
}

const missing = [];
if (inUbuntu('command -v cargo').status !== 0) missing.push('Rust (cargo)');
if (inUbuntu('command -v pkg-config').status !== 0) missing.push('pkg-config');
else {
  for (const name of PACKAGES)
    if (inUbuntu(`pkg-config --exists ${name}`).status !== 0)
      missing.push(name);
}
if (missing.length) {
  console.log(`check:linux skipped: Ubuntu is missing ${missing.join(', ')}.`);
  console.log(
    'Run these in Ubuntu (wsl -d Ubuntu), then run npm run check:linux again:\n',
  );
  for (const line of INSTALL) console.log(`  ${line}`);
  process.exit(0);
}

const drive = root[0].toLowerCase();
const repo = `/mnt/${drive}${root.slice(2).replaceAll('\\', '/')}`;
const quoted = `'${repo.replaceAll("'", "'\\''")}'`;
console.log(`check:linux: cargo check in ${DISTRO}, repo ${repo}`);
const check = inUbuntu(
  `cd ${quoted}/src-tauri && CARGO_TARGET_DIR="${TARGET_DIR}" cargo check --locked`,
  true,
);
process.exit(check.status ?? 1);
