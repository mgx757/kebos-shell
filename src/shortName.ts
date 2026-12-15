// Short shell names on tabs: "PowerShell 04" reads "PS 04". Only the names
// the app gives a session are shortened; a name the user chose is kept.
import type { Shell } from './types';

/** The label the engine names sessions after (`Shell::label` in models.rs),
 * and the short form a tab shows. */
function names(shell: Shell): [string, string] | null {
  if (shell === 'powershell') return ['PowerShell', 'PS'];
  if (shell === 'pwsh') return ['PowerShell 7', 'PS7'];
  if (shell === 'cmd') return ['Command Prompt', 'CMD'];
  if (shell === 'git-bash') return ['Git Bash', 'Bash'];
  if (shell.startsWith('wsl:')) return [shell.slice(4), 'WSL'];
  return null;
}

const escape = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** The name a tab shows: the app's own "<shell> 04" (and "… · Admin")
 * shortened, any other name as it is. */
export function shortTabName(name: string, shell: Shell): string {
  const pair = names(shell);
  if (!pair) return name;
  const [long, short] = pair;
  const match = new RegExp(`^${escape(long)} (\\d{2,})( · Admin)?$`).exec(name);
  return match ? `${short} ${match[1]}${match[2] ?? ''}` : name;
}
