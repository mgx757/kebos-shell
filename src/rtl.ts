// Arabic (and other right-to-left) text in the terminal. A terminal stores and
// draws text one cell at a time, left to right, so Arabic shows with its
// letters apart and its words backwards. This layer draws each right-to-left
// run of a visible row again, over its cells, as one piece of text: the
// browser then joins the letters and orders the run right to left. The
// buffer is untouched, so copy, search, the cursor and the shell see the text
// as it was written.
import type { IBufferCell, ITheme, Terminal } from '@xterm/xterm';

/** Letters of right-to-left scripts: Hebrew, Arabic, Syriac, Thaana, NKo,
 * Samaritan, Mandaic, Arabic supplements and presentation forms. */
const RTL = /[֐-ࣿיִ-﷿ﹰ-ﻼ]/;
/** Box drawing and block elements, `|` and tabs: the columns of tables and
 * the frames of full-screen programs. A run never crosses them. */
const WALL = /^[─-▟|\t]$/;
/** Punctuation that belongs to the end of a run when it follows it directly:
 * in right-to-left text it is drawn at the run's left end. */
const TRAILING = /^[.,:;!?…]$/;
/** Quotes and brackets: one around a run is taken in with its partner, so it
 * is drawn on the right side of the right-to-left text. */
const PAIRS: Record<string, string> = {
  '"': '"',
  "'": "'",
  '(': ')',
  '[': ']',
  '«': '»',
  '“': '”',
};

export const hasRtl = (text: string) => RTL.test(text);

export interface Run {
  /** First cell, inclusive. */
  start: number;
  /** Last cell, exclusive. */
  end: number;
  /** Text comes before the run on its row: the run is drawn from its left
   * edge, next to that text, instead of from its right edge. */
  after: boolean;
}

/**
 * The right-to-left runs of a row, given the text of each of its cells (an
 * empty string for the second half of a wide character). A run starts at a
 * right-to-left letter and ends after the last one before a wall or a gap of
 * two spaces, so the Latin words, digits and single spaces inside an Arabic
 * sentence are part of it, and a table's columns stay apart.
 */
export function findRtlRuns(cells: string[]): Run[] {
  const runs: Run[] = [];
  let first = -1;
  let last = -1;
  const close = () => {
    if (first >= 0) {
      let start = first;
      let end = last + 1;
      while (end < cells.length && TRAILING.test(cells[end])) end++;
      const open = cells[start - 1];
      if (open && PAIRS[open] && cells[end] === PAIRS[open]) {
        start--;
        end++;
      }
      const after = cells.slice(0, start).some((c) => c.trim() !== '');
      runs.push({ start, end, after });
    }
    first = -1;
    last = -1;
  };
  for (let x = 0; x < cells.length; x++) {
    const cell = cells[x];
    const gap = cell === ' ' && cells[x + 1] === ' ';
    if (WALL.test(cell) || gap) {
      close();
      continue;
    }
    if (RTL.test(cell)) {
      if (first < 0) first = x;
      last = x;
    }
  }
  close();
  return runs;
}

// --- Colours ---

const ANSI_KEYS = [
  'black',
  'red',
  'green',
  'yellow',
  'blue',
  'magenta',
  'cyan',
  'white',
  'brightBlack',
  'brightRed',
  'brightGreen',
  'brightYellow',
  'brightBlue',
  'brightMagenta',
  'brightCyan',
  'brightWhite',
] as const;

/** Colour `n` of the 256-colour palette, as CSS. */
export function paletteColour(n: number, theme: ITheme): string {
  if (n < 16) return theme[ANSI_KEYS[n]] ?? '#ffffff';
  if (n < 232) {
    const i = n - 16;
    const level = (v: number) => (v === 0 ? 0 : 55 + v * 40);
    const r = level(Math.floor(i / 36));
    const g = level(Math.floor(i / 6) % 6);
    const b = level(i % 6);
    return `rgb(${r},${g},${b})`;
  }
  const grey = 8 + (n - 232) * 10;
  return `rgb(${grey},${grey},${grey})`;
}

function rgb(value: number) {
  return `rgb(${(value >> 16) & 255},${(value >> 8) & 255},${value & 255})`;
}

/** A cell's text and background colours, after inverse video. */
export function cellColours(cell: IBufferCell, theme: ITheme) {
  const fg = cell.isFgRGB()
    ? rgb(cell.getFgColor())
    : cell.isFgPalette()
      ? paletteColour(cell.getFgColor(), theme)
      : (theme.foreground ?? '#ffffff');
  const bg = cell.isBgRGB()
    ? rgb(cell.getBgColor())
    : cell.isBgPalette()
      ? paletteColour(cell.getBgColor(), theme)
      : (theme.background ?? '#000000');
  return cell.isInverse() ? { fg: bg, bg: fg } : { fg, bg };
}

// --- The layer ---

/** Draws the right-to-left runs of the visible rows over the terminal. */
export class RtlLayer {
  private term: Terminal;
  private layer: HTMLDivElement | null = null;
  private frame = 0;
  private drawn = '';
  private disposables: { dispose(): void }[] = [];

  constructor(term: Terminal) {
    this.term = term;
    const redraw = () => this.schedule();
    this.disposables.push(
      term.onRender(redraw),
      term.onScroll(redraw),
      term.onResize(redraw),
      term.onSelectionChange(redraw),
      term.onCursorMove(redraw),
    );
  }

  /** Call once the terminal is open: the layer lives in its screen. */
  attach() {
    const screen = this.term.element?.querySelector('.xterm-screen');
    if (!screen || this.layer) return;
    this.layer = document.createElement('div');
    this.layer.className = 'rtl-layer';
    this.layer.setAttribute('aria-hidden', 'true');
    screen.appendChild(this.layer);
    this.schedule();
  }

  dispose() {
    cancelAnimationFrame(this.frame);
    for (const d of this.disposables) d.dispose();
    this.layer?.remove();
    this.layer = null;
  }

  private schedule() {
    if (this.frame || !this.layer) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      this.draw();
    });
  }

  /** Rows of the selection on screen, as [startRow, startCol, endRow, endCol]
   * in viewport rows; null when nothing is selected. */
  private selection(): [number, number, number, number] | null {
    const range = this.term.getSelectionPosition();
    if (!range) return null;
    const top = this.term.buffer.active.viewportY;
    return [range.start.y - top, range.start.x, range.end.y - top, range.end.x];
  }

  private draw() {
    const layer = this.layer;
    const screen = layer?.parentElement;
    if (!layer || !screen || this.term.rows === 0) return;
    const buffer = this.term.buffer.active;
    const theme = this.term.options.theme ?? {};
    const rect = screen.getBoundingClientRect();
    const cellW = rect.width / this.term.cols;
    const cellH = rect.height / this.term.rows;
    const selected = this.selection();
    const cursorRow = buffer.viewportY === buffer.baseY ? buffer.cursorY : -1;
    const pieces: {
      key: string;
      text: string;
      x: number;
      y: number;
      w: number;
      fg: string;
      bg: string;
      bold: boolean;
      italic: boolean;
      after: boolean;
    }[] = [];
    let cell: IBufferCell | undefined;
    for (let y = 0; y < this.term.rows; y++) {
      const line = buffer.getLine(buffer.viewportY + y);
      if (!line || !hasRtl(line.translateToString(true))) continue;
      const cells: string[] = [];
      for (let x = 0; x < line.length; x++) {
        cell = line.getCell(x, cell);
        if (!cell) break;
        cells.push(cell.getWidth() === 0 ? '' : cell.getChars() || ' ');
      }
      for (const run of findRtlRuns(cells)) {
        // The cursor or a selection inside a run shows the cells as they are.
        if (
          y === cursorRow &&
          buffer.cursorX >= run.start &&
          buffer.cursorX < run.end
        )
          continue;
        if (selected) {
          const [sy, sx, ey, ex] = selected;
          // The ends are compared with a cell to spare: the API documents
          // 1-based columns, but xterm gives 0-based ones.
          const before = y < sy || (y === sy && run.end < sx);
          const after = y > ey || (y === ey && run.start > ex);
          if (!before && !after) continue;
        }
        let first: IBufferCell | undefined;
        for (let x = run.start; x < run.end && !first; x++) {
          const c = line.getCell(x);
          if (c && RTL.test(c.getChars())) first = c;
        }
        const start = line.getCell(run.start);
        if (!first || !start) continue;
        const { fg } = cellColours(first, theme);
        const { bg } = cellColours(start, theme);
        const text = cells.slice(run.start, run.end).join('');
        pieces.push({
          key: `${y}:${run.start}:${run.end}:${run.after}:${fg}:${bg}:${text}`,
          text,
          x: run.start * cellW,
          y: y * cellH,
          w: (run.end - run.start) * cellW,
          fg,
          bg,
          bold: first.isBold() !== 0,
          italic: first.isItalic() !== 0,
          after: run.after,
        });
      }
    }
    const key = `${cellW}:${cellH}:${pieces.map((p) => p.key).join('\n')}`;
    if (key === this.drawn) return;
    this.drawn = key;
    layer.replaceChildren();
    const font = this.term.options.fontFamily ?? 'monospace';
    for (const p of pieces) {
      const box = document.createElement('div');
      box.className = p.after ? 'rtl-run rtl-after' : 'rtl-run';
      box.style.left = `${p.x}px`;
      box.style.top = `${p.y}px`;
      box.style.width = `${p.w}px`;
      box.style.height = `${cellH}px`;
      box.style.background = p.bg;
      const text = document.createElement('span');
      text.dir = 'rtl';
      text.textContent = p.text;
      text.style.color = p.fg;
      text.style.fontFamily = `${font}, "Segoe UI", Tahoma, sans-serif`;
      text.style.fontSize = `${this.term.options.fontSize ?? 13}px`;
      text.style.lineHeight = `${cellH}px`;
      if (p.bold) text.style.fontWeight = 'bold';
      if (p.italic) text.style.fontStyle = 'italic';
      box.appendChild(text);
      layer.appendChild(box);
      // Joined Arabic is usually narrower than its cells; when it is wider,
      // it is squeezed to fit rather than spilling over its neighbours.
      const natural = text.scrollWidth;
      if (natural > p.w && natural > 0)
        text.style.transform = `scaleX(${p.w / natural})`;
    }
  }
}
