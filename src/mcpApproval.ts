// The agent-approval dialog's rules, kept apart from React so they can be
// tested: what the dialog shows, what Enter does, and the setup commands for
// Claude Code and Codex.

/** The Allow button ignores clicks this long after the dialog opens, so a
 * click or key meant for the terminal can't approve by accident. */
export const ALLOW_DELAY_MS = 700;

/** The text the dialog shows: always the whole detail, never a preview, so
 * the user approves exactly what runs. The box scrolls; the back end caps a
 * command at 2,000 characters. */
export function shownDetail(detail: string): string {
  return detail;
}

/** Whether a key in the dialog must be swallowed: Enter never approves,
 * whatever has focus; it only works on the other buttons. */
export function swallowKey(key: string, onAllow: boolean): boolean {
  return onAllow && (key === 'Enter' || key === 'NumpadEnter');
}

export function secondsLeft(deadline: number, now: number): number {
  return Math.max(0, Math.ceil((deadline - now) / 1000));
}

/** `claude mcp add`, with the path quoted for the shell it is pasted into.
 * PowerShell gets single quotes (any `'` doubled), where `$` and backticks
 * stay plain text; cmd gets double quotes. */
export function claudeSetup(exe: string, shell: 'powershell' | 'cmd'): string {
  const quoted =
    shell === 'powershell' ? `'${exe.replace(/'/g, "''")}'` : `"${exe}"`;
  return `claude mcp add oluza -- ${quoted} --mcp`;
}

/** The lines for Codex's `~/.codex/config.toml`, as a TOML basic string. */
export function codexSetup(exe: string): string {
  const quoted = exe.replace(/\\/g, '\\\\').replace(/"/g, '\\"');
  return `[mcp_servers.oluza]\ncommand = "${quoted}"\nargs = ["--mcp"]`;
}
