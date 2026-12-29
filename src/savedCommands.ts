// Saved commands and their placeholders. `{port}` asks for a value when the
// command runs and `{port=3000}` offers one; `{{port}}` stays as `{port}`.
// Pure functions, so they can be tested.
import type { SavedCommand } from './types';

/** `{name}` or `{name=default}`, or the same in double braces. `${name}` is a
 * shell variable and `@{name=1}` a PowerShell table: neither asks. */
const PLACEHOLDER =
  /\{\{([\p{L}_][\p{L}\p{M}\p{N}_-]*)\}\}|(?<![$@{])\{([\p{L}_][\p{L}\p{M}\p{N}_-]*)(?:=([^{}]*))?\}(?!\})/gu;

export interface Placeholder {
  name: string;
  /** The value offered; empty when the command gives none. */
  value: string;
}

/** What a command asks for, each name once, in order. */
export function placeholders(command: string): Placeholder[] {
  const found = new Map<string, string>();
  for (const [, , name, value] of command.matchAll(PLACEHOLDER)) {
    if (name === undefined) continue;
    // The first default given for a name counts.
    if (!found.get(name)) found.set(name, value ?? '');
  }
  return [...found].map(([name, value]) => ({ name, value }));
}

/** The line to run. Values go in exactly as typed: quoting is the user's. */
export function fillCommand(
  command: string,
  values: Readonly<Record<string, string>>,
): string {
  return command.replace(
    PLACEHOLDER,
    (whole: string, kept?: string, name?: string) => {
      if (kept !== undefined) return `{${kept}}`;
      return name !== undefined && Object.hasOwn(values, name)
        ? values[name]
        : whole;
    },
  );
}

/** Whether every word of `query` is in the command's name, text or project. */
export function commandMatches(
  command: SavedCommand,
  project: string | undefined,
  query: string,
): boolean {
  const text =
    `${command.name} ${command.command} ${project ?? ''}`.toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .every((word) => text.includes(word));
}

/** A name to offer for a command: its first words, without its values. */
export function suggestName(command: string): string {
  return command.trim().split(/\s+/).slice(0, 3).join(' ').slice(0, 60);
}
