/**
 * Checks for the host form. The back end (`ssh.rs`) decides what is allowed;
 * these only give an early, inline answer for the same rules. The identity
 * file's existence is left to the back end.
 */
import type { ImportedHost } from './types';

export type HostField =
  | 'name'
  | 'host'
  | 'port'
  | 'user'
  | 'identity'
  | 'jump'
  | 'tmux'
  | 'forwards';

/** A tmux session name, as ssh.rs allows it. */
export const validTmux = (name: string) =>
  /^[A-Za-z0-9_][A-Za-z0-9_-]{0,31}$/.test(name);

/** A port forward as typed in the form. */
export interface ForwardRow {
  local: string;
  remoteHost: string;
  remote: string;
}

export const MAX_FORWARDS = 10;

/** Whether the typed forwards can be saved: ports 1–65535, a host name or
 * address, each local port once, at most 10. */
export function forwardsValid(rows: ForwardRow[]): boolean {
  if (rows.length > MAX_FORWARDS) return false;
  const locals = new Set<string>();
  return rows.every((row) => {
    const local = row.local.trim();
    if (!validPort(local) || !validPort(row.remote.trim())) return false;
    if (!validHost(row.remoteHost.trim())) return false;
    if (locals.has(local)) return false;
    locals.add(local);
    return true;
  });
}

const USER = /^[A-Za-z0-9._][A-Za-z0-9._-]{0,63}$/;
const HOST = /^[A-Za-z0-9][A-Za-z0-9._-]{0,252}$/;
const IPV6 = /^\[[0-9A-Fa-f:.]+\]$/;

export const validHost = (host: string) => HOST.test(host) || IPV6.test(host);
export const validUser = (user: string) => USER.test(user);
export const validPort = (port: string) =>
  /^\d{1,5}$/.test(port) && Number(port) >= 1 && Number(port) <= 65535;
export const validName = (name: string) => {
  const length = [...name.trim()].length;
  return length >= 1 && length <= 60 && !/[\u0000-\u001f\u007f]/.test(name);
};

/** `[user@]host[:port]`. */
export function validJump(jump: string) {
  const at = jump.indexOf('@');
  const user = at >= 0 ? jump.slice(0, at) : null;
  const rest = at >= 0 ? jump.slice(at + 1) : jump;
  if (user !== null && !validUser(user)) return false;
  const colon = rest.lastIndexOf(':');
  const hasPort =
    colon > 0 && !rest.endsWith(']') && !rest.slice(colon).includes(']');
  const host = hasPort ? rest.slice(0, colon) : rest;
  return validHost(host) && (!hasPort || validPort(rest.slice(colon + 1)));
}

export const isAbsoluteWindowsPath = (path: string) =>
  /^[A-Za-z]:[\\/]/.test(path) || /^\\\\[^\\]/.test(path);

/** The fields that are wrong, each with the reason's code. Empty means valid. */
export function hostProblems(form: {
  name: string;
  host: string;
  port: string;
  user: string;
  identity: string;
  jump: string;
  tmux?: string | null;
  forwards?: ForwardRow[];
}): Partial<Record<HostField, string>> {
  const problems: Partial<Record<HostField, string>> = {};
  if (!validName(form.name)) problems.name = 'name';
  if (!validHost(form.host.trim())) problems.host = 'host';
  if (!validPort(form.port.trim())) problems.port = 'port';
  if (!validUser(form.user.trim())) problems.user = 'user';
  if (form.identity.trim() && !isAbsoluteWindowsPath(form.identity.trim()))
    problems.identity = 'identity';
  if (form.jump.trim() && !validJump(form.jump.trim())) problems.jump = 'jump';
  if (form.tmux != null && !validTmux(form.tmux.trim())) problems.tmux = 'tmux';
  if (form.forwards && !forwardsValid(form.forwards))
    problems.forwards = 'forwards';
  return problems;
}

/** Entries of an import that may be ticked and sent: those without a problem. */
export const importable = (entries: ImportedHost[]) =>
  entries.filter((entry) => !entry.problem);
