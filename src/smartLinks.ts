import type { IBuffer, ILink, ILinkProvider, Terminal } from '@xterm/xterm';

/** A link found in a line of output. `start` and `end` are offsets in the text. */
export type LinkCandidate =
  | { kind: 'url'; start: number; end: number; text: string }
  | {
      kind: 'file';
      start: number;
      end: number;
      text: string;
      /** The path as written, without the line and column. */
      path: string;
      line?: number;
      col?: number;
    };

/** Longer lines are not searched: output can be arbitrary, and so can a line. */
const MAX_LINE = 4000;

const URL_PATTERN = /https?:\/\/[^\s<>"'`\u0000-\u001f]+/gi;

const NAME = '[^\\s:*?"\'<>|()\\[\\]{},;`\\\\/]';
/**
 * A path with an extension, then an optional location: `:line`, `:line:col`
 * or `(line,col)`. A drive (`C:\`) or `./` / `../` may start it. The path may
 * not touch word characters, `/`, `\` or `.` before it, or a word after it. A
 * `\` after it is fine when it escapes a quote (`\"`), as in JSON output.
 */
const FILE_PATTERN = new RegExp(
  `(?<![\\w\\\\/.:@~-])((?:[A-Za-z]:[\\\\/]|\\.{1,2}[\\\\/])?(?:${NAME}+[\\\\/])*${NAME}+\\.[A-Za-z][A-Za-z0-9_+-]{0,9})` +
    `(?::(\\d+)(?::(\\d+))?|\\((\\d+),(\\d+)\\))?(?![\\w/]|\\\\(?!["']))`,
  'g',
);

/** Trailing marks that end a sentence rather than a URL; `)` only when unmatched. */
function trimUrl(url: string): string {
  let end = url.length;
  while (end > 0) {
    const last = url[end - 1];
    if (/[.,;:!?'"\]}>]/.test(last)) end -= 1;
    else if (last === ')') {
      const body = url.slice(0, end);
      const opens = body.split('(').length - 1;
      const closes = body.split(')').length - 1;
      if (closes > opens) end -= 1;
      else break;
    } else break;
  }
  return url.slice(0, end);
}

/** The links in one line of output, in order, without overlaps. */
export function findLinks(text: string): LinkCandidate[] {
  if (text.length > MAX_LINE) return [];
  const found: LinkCandidate[] = [];
  for (const match of text.matchAll(URL_PATTERN)) {
    const url = trimUrl(match[0]);
    // Nothing after the scheme is not a link.
    if (url.length <= match[0].indexOf('//') + 2) continue;
    found.push({
      kind: 'url',
      start: match.index,
      end: match.index + url.length,
      text: url,
    });
  }
  for (const match of text.matchAll(FILE_PATTERN)) {
    const start = match.index;
    const end = start + match[0].length;
    if (found.some((u) => start < u.end && end > u.start)) continue;
    const path = match[1];
    const lineText = match[2] ?? match[4];
    const colText = match[3] ?? match[5];
    // A bare `name.ext` is too often prose ("e.g", "v1.x"). A folder
    // separator or a line number says it is a reference.
    if (!/[\\/]/.test(path) && lineText === undefined) continue;
    found.push({
      kind: 'file',
      start,
      end,
      text: match[0],
      path,
      line: lineText === undefined ? undefined : Number(lineText),
      col: colText === undefined ? undefined : Number(colText),
    });
  }
  return found.sort((a, b) => a.start - b.start);
}

/** Asks whether a file reference names a real file, relative to `cwd`. */
export type FileCheck = (
  path: string,
  cwd: string | undefined,
) => Promise<boolean>;

/**
 * The links of a line that are worth showing: every URL, and the file
 * references whose file exists. A reference to a missing file is dropped.
 */
export async function usableLinks(
  text: string,
  cwd: string | undefined,
  exists: FileCheck,
): Promise<LinkCandidate[]> {
  const candidates = findLinks(text);
  const keep = await Promise.all(
    candidates.map((c) =>
      c.kind === 'url' ? Promise.resolve(true) : exists(c.path, cwd),
    ),
  );
  return candidates.filter((_, i) => keep[i]);
}

/** Remembers answers so scrolling and hovering don't ask again. */
export function cachedCheck(check: FileCheck, limit = 500): FileCheck {
  const answers = new Map<string, Promise<boolean>>();
  return (path, cwd) => {
    const key = `${cwd ?? ''}\u0000${path}`;
    let answer = answers.get(key);
    if (!answer) {
      if (answers.size >= limit) answers.clear();
      answer = check(path, cwd).catch(() => false);
      answers.set(key, answer);
    }
    return answer;
  };
}

/** Rows of one wrapped line, with where each starts in the joined text. */
type Row = { y: number; offset: number; length: number };

function wrappedLine(buffer: IBuffer, y: number) {
  let first = y;
  while (first > 1 && buffer.getLine(first - 1)?.isWrapped) first -= 1;
  const rows: Row[] = [];
  let text = '';
  for (let row = first; ; row += 1) {
    const line = buffer.getLine(row - 1);
    if (!line) break;
    const next = buffer.getLine(row);
    const part = line.translateToString(!next?.isWrapped);
    rows.push({ y: row, offset: text.length, length: part.length });
    text += part;
    if (!next?.isWrapped) break;
  }
  return { text, rows };
}

/** The cell (1-based, as xterm wants) of an offset in the joined text. */
function cellAt(rows: Row[], offset: number): { x: number; y: number } {
  const row = [...rows].reverse().find((r) => offset >= r.offset) ?? rows[0];
  return { x: offset - row.offset + 1, y: row.y };
}

export interface LinkActions {
  /** The folder the session last reported. */
  cwd: () => string | undefined;
  /** File links are off for SSH sessions. */
  files: () => boolean;
  exists: FileCheck;
  openUrl: (url: string) => void;
  openFile: (link: Extract<LinkCandidate, { kind: 'file' }>) => void;
  /** Shows or clears the hint "Ctrl+click to open". */
  hint: (text: string | null) => void;
}

/** An xterm link provider: URLs and file references, opened with Ctrl+click. */
export function linkProvider(
  term: Terminal,
  actions: LinkActions,
  hint: string,
): ILinkProvider {
  const exists = cachedCheck(actions.exists);
  return {
    provideLinks(y, callback) {
      const { text, rows } = wrappedLine(term.buffer.active, y);
      const cwd = actions.cwd();
      const checked: FileCheck = actions.files()
        ? exists
        : () => Promise.resolve(false);
      usableLinks(text, cwd, checked)
        .then((links) => {
          const here = links
            .map((link) => ({
              link,
              start: cellAt(rows, link.start),
              end: cellAt(rows, link.end - 1),
            }))
            .filter(({ start, end }) => start.y <= y && end.y >= y);
          callback(
            here.length === 0
              ? undefined
              : here.map(({ link, start, end }): ILink => ({
                  range: { start, end },
                  text: link.text,
                  decorations: { underline: true, pointerCursor: true },
                  activate(event) {
                    if (!event.ctrlKey) return;
                    if (link.kind === 'url') actions.openUrl(link.text);
                    else actions.openFile(link);
                  },
                  hover: () => actions.hint(hint),
                  leave: () => actions.hint(null),
                })),
          );
        })
        .catch(() => callback(undefined));
    },
  };
}
