// Pure helpers of the changes panel (ChangesPanel.tsx), tested on their own.

/** The folder and the file name of a repository path. */
export function splitPath(path: string): [string, string] {
  const cut = path.lastIndexOf('/');
  return cut < 0 ? ['', path] : [path.slice(0, cut + 1), path.slice(cut + 1)];
}

export type DiffLineKind = 'add' | 'del' | 'hunk' | 'meta' | 'context';

/** Classifies a unified-diff line by its first character. */
export function diffLineKind(line: string, inHeader: boolean): DiffLineKind {
  if (line.startsWith('@@')) return 'hunk';
  if (inHeader) return 'meta';
  if (line.startsWith('+')) return 'add';
  if (line.startsWith('-')) return 'del';
  if (line.startsWith('\\')) return 'meta';
  return 'context';
}

/** Splits diff text into lines with their kind; the header before the first
 * hunk is meta. */
export function diffLines(text: string) {
  const lines = text.replace(/\n$/, '').split('\n');
  let inHeader = true;
  return lines.map((line) => {
    if (line.startsWith('@@')) inHeader = false;
    else if (line.startsWith('diff --git')) inHeader = true;
    return { line, kind: diffLineKind(line, inHeader) };
  });
}

/** How long ago `at` (seconds) was, for a checkpoint list: "5 minutes ago". */
export function timeAgo(at: number, nowMs: number, lang: string): string {
  const seconds = Math.round(at - nowMs / 1000);
  const format = new Intl.RelativeTimeFormat(lang, { numeric: 'auto' });
  const steps: [Intl.RelativeTimeFormatUnit, number][] = [
    ['day', 86400],
    ['hour', 3600],
    ['minute', 60],
  ];
  for (const [unit, size] of steps) {
    if (Math.abs(seconds) >= size)
      return format.format(Math.round(seconds / size), unit);
  }
  return format.format(Math.min(0, seconds), 'second');
}
