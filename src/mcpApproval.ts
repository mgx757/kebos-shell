// The agent-approval dialog's rules, kept apart from React so they can be
// tested: what Enter does, when the text needs "Show all", and the setup
// commands for Claude Code and Codex.

/** The detail is shown in full up to this many characters or lines. */
export const PREVIEW_CHARS = 600;
export const PREVIEW_LINES = 8;

/** The Allow button ignores clicks this long after the dialog opens, so a
 * click or key meant for the terminal can't approve by accident. */
export const ALLOW_DELAY_MS = 700;

export function needsShowAll(detail: string): boolean {
  return (
    detail.length > PREVIEW_CHARS || detail.split('\n').length > PREVIEW_LINES
  );
}

/** The shortened text, marked as cut, for when "Show all" is not pressed. */
export function preview(detail: string): string {
  if (!needsShowAll(detail)) return detail;
  const lines = detail.split('\n').slice(0, PREVIEW_LINES).join('\n');
  return `${lines.slice(0, PREVIEW_CHARS)}…`;
}

/** Whether a key in the dialog must be swallowed: Enter never approves,
 * whatever has focus; it only works on the other buttons. */
export function swallowKey(key: string, onAllow: boolean): boolean {
  return onAllow && (key === 'Enter' || key === 'NumpadEnter');
}

export function secondsLeft(deadline: number, now: number): number {
  return Math.max(0, Math.ceil((deadline - now) / 1000));
}

/** `claude mcp add`, with the path quoted for PowerShell and cmd alike. */
export function claudeSetup(exe: string): string {
  return `claude mcp add oluza -- "${exe}" --mcp`;
}

/** The lines for Codex's `~/.codex/config.toml`, as a TOML basic string. */
export function codexSetup(exe: string): string {
  const quoted = exe.replace(/\\/g, '\\\\').replace(/"/g, '\\"');
  return `[mcp_servers.oluza]\ncommand = "${quoted}"\nargs = ["--mcp"]`;
}
