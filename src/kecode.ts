import type { Session } from './types';

/** What kecode's page tells the window: approvals waiting and work going on. */
export interface KecodeAttention {
  pending: number;
  working: boolean;
}
/** The exact `kecode:attention` message kecode posts to its parent frame. */
export function parseKecodeAttention(data: unknown): KecodeAttention | null {
  if (typeof data !== 'object' || data === null || Array.isArray(data))
    return null;
  const keys = Object.keys(data).sort().join(',');
  if (keys !== 'pending,type,working') return null;
  const m = data as Record<string, unknown>;
  if (
    m.type !== 'kecode:attention' ||
    typeof m.pending !== 'number' ||
    !Number.isInteger(m.pending) ||
    m.pending < 0 ||
    m.pending > 9999 ||
    typeof m.working !== 'boolean'
  )
    return null;
  return { pending: m.pending, working: m.working };
}

/** A Windows drive path or a UNC-free absolute folder the back end can check.
 * The back end has the final say; this only hides the button for the rest. */
export const isAbsoluteLocal = (path: string) => /^[A-Za-z]:[\/]/.test(path);

/** The folder a session shows, for Open in kecode: none for SSH and WSL
 * sessions, whose folders are not Windows folders. */
export function kecodeFolder(session: Session): string | null {
  if (session.shell.startsWith('ssh:') || session.shell.startsWith('wsl:'))
    return null;
  const folder = session.cwd ?? session.directory;
  return isAbsoluteLocal(folder) ? folder : null;
}
