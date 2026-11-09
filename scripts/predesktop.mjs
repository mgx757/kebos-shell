// Runs before `npm run desktop`. Vite uses port 1420 with --strictPort, so a dev
// server left over from an earlier run makes `tauri dev` fail. If the port is
// held by a node.exe running this repo's vite, that process (and its children)
// is stopped. Any other holder is left alone and reported.
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const PORT = 1420;
const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

if (process.platform !== 'win32') process.exit(0);

function holders() {
  const script = `
    $ids = @(Get-NetTCPConnection -LocalPort ${PORT} -State Listen -ErrorAction SilentlyContinue |
      Select-Object -ExpandProperty OwningProcess -Unique)
    @($ids | ForEach-Object {
      $p = Get-CimInstance Win32_Process -Filter "ProcessId=$_" -ErrorAction SilentlyContinue
      [pscustomobject]@{ pid = [int]$_; name = $p.Name; commandLine = $p.CommandLine }
    }) | ConvertTo-Json -Compress`;
  const out = execFileSync(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-Command', script],
    { encoding: 'utf8', windowsHide: true },
  ).trim();
  // ConvertTo-Json prints a single holder as a bare object.
  if (!out) return [];
  const parsed = JSON.parse(out);
  return Array.isArray(parsed) ? parsed : [parsed];
}

/** A node.exe whose command line runs vite from this repo. */
function isOurVite({ name, commandLine }) {
  if (!name || name.toLowerCase() !== 'node.exe' || !commandLine) return false;
  const line = commandLine.toLowerCase().replaceAll('/', '\\');
  const root = repo.toLowerCase().replaceAll('/', '\\');
  return line.includes(`${root}\\node_modules\\`) && line.includes('vite');
}

let found;
try {
  found = holders();
} catch (error) {
  console.log(`predesktop: could not check port ${PORT}: ${error.message}`);
  process.exit(0);
}
if (found.length === 0) {
  console.log(`predesktop: port ${PORT} is free.`);
  process.exit(0);
}
for (const holder of found) {
  const what = `PID ${holder.pid} ${holder.name ?? '(unknown)'}: ${holder.commandLine ?? '(no command line)'}`;
  if (isOurVite(holder)) {
    console.log(
      `predesktop: stopping this repo's vite on port ${PORT}: ${what}`,
    );
    try {
      execFileSync('taskkill.exe', ['/PID', String(holder.pid), '/T', '/F'], {
        stdio: 'ignore',
        windowsHide: true,
      });
    } catch (error) {
      console.log(
        `predesktop: could not stop PID ${holder.pid}: ${error.message}`,
      );
    }
  } else {
    console.log(
      `predesktop: port ${PORT} is held by another process, left alone: ${what}`,
    );
  }
}
