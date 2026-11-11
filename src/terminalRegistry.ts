import type { Terminal } from '@xterm/xterm';

// Live xterm instances by session id, so that search and export can read every
// session's buffer, shown or not.
const terminals = new Map<string, () => Terminal | null>();

export function registerTerminal(id: string, get: () => Terminal | null) {
  terminals.set(id, get);
  return () => {
    if (terminals.get(id) === get) terminals.delete(id);
  };
}

export function terminalOf(id: string): Terminal | null {
  return terminals.get(id)?.() ?? null;
}

/** The text of one buffer line (trailing blanks trimmed). */
export function lineText(term: Terminal, row: number): string {
  return term.buffer.active.getLine(row)?.translateToString(true) ?? '';
}

/** A session's whole buffer (or rows `first..last`) as plain text: wrapped lines are joined again and
 * trailing blank lines dropped. */
export function bufferText(
  term: Terminal,
  rows?: readonly [number, number],
): string {
  const buffer = term.buffer.active;
  const [first, end] = rows ?? [0, buffer.length - 1];
  const lines: string[] = [];
  for (let row = first; row <= end; row++) {
    const line = buffer.getLine(row);
    if (!line) continue;
    const text = line.translateToString(true);
    if (line.isWrapped && row > first && lines.length)
      lines[lines.length - 1] += text;
    else lines.push(text);
  }
  while (lines.length && lines[lines.length - 1] === '') lines.pop();
  return lines.join('\n');
}

/** A session's whole buffer with its colours and styles, as ANSI sequences. */
export function bufferAnsi(
  term: Terminal,
  rows?: readonly [number, number],
): string {
  const buffer = term.buffer.active;
  const [first, end] = rows ?? [0, buffer.length - 1];
  const out: string[] = [];
  const cell = buffer.getNullCell();
  const reset = '\x1b[0m';
  let last = reset;
  for (let row = first; row <= end; row++) {
    const line = buffer.getLine(row);
    if (!line) continue;
    let text = '';
    const end = line.translateToString(true).length;
    for (let col = 0; col < end; col++) {
      const c = line.getCell(col, cell);
      if (!c || c.getWidth() === 0) continue;
      const style = sgr(c);
      if (style !== last) {
        text += style;
        last = style;
      }
      text += c.getChars() || ' ';
    }
    if (line.isWrapped && row > first && out.length)
      out[out.length - 1] += text;
    else out.push(text);
  }
  while (out.length && out[out.length - 1] === '') out.pop();
  return `${out.join('\n')}${last === reset ? '' : reset}\n`;
}

interface CellLike {
  isBold(): number;
  isDim(): number;
  isItalic(): number;
  isUnderline(): number;
  isInverse(): number;
  isFgRGB(): boolean;
  isFgPalette(): boolean;
  isBgRGB(): boolean;
  isBgPalette(): boolean;
  getFgColor(): number;
  getBgColor(): number;
}

function colour(base: 38 | 48, rgb: boolean, palette: boolean, value: number) {
  if (rgb)
    return `${base};2;${(value >> 16) & 255};${(value >> 8) & 255};${value & 255}`;
  if (palette) return `${base};5;${value}`;
  return '';
}

/** The SGR sequence that sets exactly this cell's style from a reset state. */
function sgr(c: CellLike): string {
  const parts = ['0'];
  if (c.isBold()) parts.push('1');
  if (c.isDim()) parts.push('2');
  if (c.isItalic()) parts.push('3');
  if (c.isUnderline()) parts.push('4');
  if (c.isInverse()) parts.push('7');
  const fg = colour(38, c.isFgRGB(), c.isFgPalette(), c.getFgColor());
  const bg = colour(48, c.isBgRGB(), c.isBgPalette(), c.getBgColor());
  if (fg) parts.push(fg);
  if (bg) parts.push(bg);
  return parts.length === 1 ? '\x1b[0m' : `\x1b[${parts.join(';')}m`;
}

/** The default file name: `<session name>-<yyyy-mm-dd-hhmm>.<ext>`. */
export function exportName(name: string, ext: 'txt' | 'log', now = new Date()) {
  const p = (n: number) => String(n).padStart(2, '0');
  const stamp = `${now.getFullYear()}-${p(now.getMonth() + 1)}-${p(now.getDate())}-${p(now.getHours())}${p(now.getMinutes())}`;
  const safe =
    name
      .replace(/[<>:"/\\|?*\x00-\x1f]/g, '_')
      .trim()
      .replace(/[. ]+$/, '') || 'session';
  return `${safe}-${stamp}.${ext}`;
}
