import type { IDecoration, IMarker, Terminal } from '@xterm/xterm';
import {
  BlockTracker,
  LABEL_AFTER_MS,
  canRerun,
  durationLabel,
  nextPrompt,
  outputRows,
} from './commandBlocks';
import type { Block, BlockHost, BlockStatus, Pos } from './commandBlocks';
import { bufferText } from './terminalRegistry';

/** What the block toolbar shows; `top` is in pixels from the top of the
 * terminal's screen. */
export interface BlockToolbar {
  id: number;
  status: BlockStatus;
  exitCode: number | null;
  top: number;
  canRerun: boolean;
  hasOutput: boolean;
}

export interface BlockViewOptions {
  /** The session is running and takes input. */
  live(): boolean;
  /** Writes text to the session, as typing would. */
  write(text: string): void;
  /** A command started running. */
  started?(command: string): void;
}

/** The OSC that carries the shell integration's marks. */
const SHELL_MARKS = 133;

function hostOf(term: Terminal): BlockHost {
  const normal = () => term.buffer.active.type === 'normal';
  return {
    mark: (offset = 0) => (normal() ? term.registerMarker(offset) : undefined),
    cursor: () => {
      const buffer = term.buffer.active;
      return { row: buffer.baseY + buffer.cursorY, col: buffer.cursorX };
    },
    read: (from: Pos, to?: Pos) => {
      const buffer = term.buffer.active;
      let text = '';
      let last = from.row;
      for (let row = from.row; row < buffer.length; row++) {
        const line = buffer.getLine(row);
        if (!line) break;
        if (row > from.row) {
          if (to ? row > to.row : !line.isWrapped) break;
          if (!line.isWrapped) text += '\n';
        }
        const start = row === from.row ? from.col : 0;
        const end = to && row === to.row ? to.col : undefined;
        text += line.translateToString(end === undefined, start, end);
        last = row;
      }
      return { text, lastRow: last };
    },
    now: () => Date.now(),
  };
}

/**
 * Command blocks for one live terminal: tracks the marks, draws the gutter
 * and the duration labels, and backs the block toolbar and the block keys.
 */
export class BlockView {
  readonly tracker: BlockTracker;
  private term: Terminal;
  private options: BlockViewOptions;
  private layer: HTMLDivElement | null = null;
  private bars: HTMLDivElement[] = [];
  private labels = new Map<
    number,
    { marker: IMarker; decoration?: IDecoration }
  >();
  private frame = 0;
  private enabled = true;
  private hovered: Block | null = null;
  private selected: Block | null = null;
  private selecting = false;
  private lastJump: number | null = null;
  private shown: BlockToolbar | null = null;
  private listeners = new Set<(toolbar: BlockToolbar | null) => void>();
  private disposables: { dispose(): void }[] = [];

  constructor(term: Terminal, options: BlockViewOptions) {
    this.term = term;
    this.options = options;
    this.tracker = new BlockTracker(hostOf(term), {
      changed: () => this.schedule(),
      started: (block) => this.options.started?.(block.command),
      ended: (block) => this.label(block),
      removed: (block) => {
        this.unlabel(block.id);
        if (this.hovered === block) this.hovered = null;
        if (this.selected === block) this.selected = null;
      },
    });
    this.disposables.push(
      term.parser.registerOscHandler(SHELL_MARKS, (data) => {
        this.tracker.handle(data);
        return true;
      }),
      term.onLineFeed(() => this.tracker.lineFeed()),
      term.onRender(() => this.schedule()),
      term.onScroll(() => this.schedule()),
      term.onSelectionChange(() => {
        if (this.selecting || !this.selected) return;
        this.selected = null;
        this.schedule();
      }),
    );
  }

  /** Call once the terminal is open: the gutter lives in its screen. */
  attach() {
    const screen = this.term.element?.querySelector('.xterm-screen');
    if (!screen || this.layer) return;
    this.layer = document.createElement('div');
    this.layer.className = 'block-gutter';
    this.layer.setAttribute('aria-hidden', 'true');
    screen.appendChild(this.layer);
    this.schedule();
  }

  setEnabled(on: boolean) {
    this.enabled = on;
    this.term.element?.classList.toggle('blocks-off', !on);
    if (!on) {
      this.hovered = null;
      this.selected = null;
    }
    this.schedule();
  }

  subscribe(listener: (toolbar: BlockToolbar | null) => void) {
    this.listeners.add(listener);
    listener(this.shown);
    return () => {
      this.listeners.delete(listener);
    };
  }

  /** Erase in display (ESC[2J or ESC[3J), seen before the terminal applies
   * it. ESC[2J erases the screen unless it is pushed into the scrollback
   * (`kept`), as does ESC[J with the cursor at the top left; ESC[3J erases
   * the scrollback above it. Marks of commands that
   * were on the erased rows go too, so `cls` leaves none behind. */
  erased(mode: number, kept: boolean) {
    const buffer = this.term.buffer.active;
    const top = buffer.baseY;
    // Home, then erase below: the other way a screen is cleared.
    const fromHome = mode === 0 && buffer.cursorX === 0 && buffer.cursorY === 0;
    if ((mode === 2 && !kept) || fromHome) this.tracker.erased(top, Infinity);
    else if (mode === 3) this.tracker.erased(-Infinity, top);
    else return;
    this.schedule();
  }

  dispose() {
    cancelAnimationFrame(this.frame);
    for (const d of this.disposables) d.dispose();
    for (const id of [...this.labels.keys()]) this.unlabel(id);
    this.tracker.dispose();
    this.layer?.remove();
    this.layer = null;
    this.listeners.clear();
  }

  // --- Pointer and toolbar ---

  /** The pointer moved over the terminal (a client y), or left it (null). */
  hover(clientY: number | null) {
    let block: Block | null = null;
    if (clientY !== null && this.enabled) {
      const metrics = this.metrics();
      if (metrics) {
        const row =
          Math.floor((clientY - metrics.top) / metrics.cell) +
          this.term.buffer.active.viewportY;
        block = this.tracker.blockAt(row);
      }
    }
    if (block === this.hovered) return;
    this.hovered = block;
    this.publish();
  }

  find(id: number): Block | null {
    return this.tracker.blocks.find((b) => b.id === id) ?? null;
  }

  command(id: number): string {
    return this.find(id)?.command ?? '';
  }

  /** The command running now, as typed; null at a prompt. */
  runningCommand(): string | null {
    return this.tracker.running?.command ?? null;
  }

  /** The output rows of a block, for copy and save. */
  outputRange(id: number): [number, number] | null {
    const block = this.find(id);
    return block && block.status !== 'running' ? outputRows(block) : null;
  }

  outputText(id: number): string | null {
    const rows = this.outputRange(id);
    return rows ? bufferText(this.term, rows) : null;
  }

  canRerun(id: number): boolean {
    const block = this.find(id);
    return (
      !!block &&
      !block.command.includes('\n') &&
      canRerun(this.tracker, block, this.options.live())
    );
  }

  rerun(id: number): boolean {
    if (!this.canRerun(id)) return false;
    this.options.write(`${this.command(id)}\r`);
    return true;
  }

  /** Selects the whole block: its prompt, command and output. */
  selectBlock(id: number) {
    const block = this.find(id);
    if (!block) return;
    this.select(block, [block.prompt.line, this.tracker.lastRow(block)]);
  }

  // --- Keys and the palette ---

  previousPrompt() {
    this.jump(-1);
  }

  nextPrompt() {
    this.jump(1);
  }

  /** Selects the output of the block before the selected one (or the last). */
  selectPreviousOutput() {
    const withOutput = this.tracker.blocks.filter(
      (b) => outputRows(b) !== null,
    );
    if (!withOutput.length) return;
    const at = this.selected ? withOutput.indexOf(this.selected) : -1;
    const block =
      at < 0
        ? withOutput[withOutput.length - 1]
        : withOutput[Math.max(0, at - 1)];
    const rows = outputRows(block);
    if (rows) this.select(block, rows);
  }

  /** Scrolls to the last failed command and selects it. False if none. */
  jumpToLastFailed(): boolean {
    const failed = [...this.tracker.blocks]
      .reverse()
      .find((b) => b.status === 'failed');
    if (!failed) return false;
    this.selectBlock(failed.id);
    this.term.scrollToLine(failed.prompt.line);
    return true;
  }

  /** From the bottom, up goes to the prompt above the current one; after a
   * jump, the next jump starts from where the last one landed. */
  private jump(direction: -1 | 1) {
    const buffer = this.term.buffer.active;
    if (buffer.type !== 'normal') return;
    const rows = this.tracker.promptRows();
    const top = buffer.viewportY;
    const from =
      this.lastJump !== null && top === Math.min(this.lastJump, buffer.baseY)
        ? this.lastJump
        : top >= buffer.baseY
          ? (rows[rows.length - 1] ?? buffer.baseY + buffer.cursorY)
          : top;
    const target = nextPrompt(rows, from, direction);
    if (target === null) {
      if (direction > 0) this.term.scrollToBottom();
      this.lastJump = null;
      return;
    }
    this.lastJump = target;
    this.term.scrollToLine(target);
  }

  private select(block: Block, [first, last]: [number, number]) {
    this.selecting = true;
    this.term.selectLines(first, last);
    this.selecting = false;
    this.selected = block;
    const buffer = this.term.buffer.active;
    if (first < buffer.viewportY || first >= buffer.viewportY + this.term.rows)
      this.term.scrollToLine(first);
    this.publish();
  }

  // --- Drawing ---

  private metrics() {
    const screen = this.layer?.parentElement;
    if (!screen || this.term.rows === 0) return null;
    const rect = screen.getBoundingClientRect();
    return { top: rect.top, cell: rect.height / this.term.rows };
  }

  private schedule() {
    if (this.frame) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      this.draw();
      this.publish();
    });
  }

  private draw() {
    const layer = this.layer;
    const metrics = this.metrics();
    if (!layer || !metrics) return;
    const buffer = this.term.buffer.active;
    const show = this.enabled && buffer.type === 'normal';
    layer.hidden = !show;
    if (!show) return;
    const theme = this.term.options.theme ?? {};
    layer.style.setProperty('--block-success', theme.green ?? '#3fb950');
    layer.style.setProperty('--block-failed', theme.red ?? '#f85149');
    layer.style.setProperty('--block-neutral', theme.foreground ?? '#888');
    const top = buffer.viewportY;
    const bottom = top + this.term.rows - 1;
    let used = 0;
    for (const block of this.tracker.blocks) {
      const first = block.prompt.line;
      const last = this.tracker.lastRow(block);
      if (last < top || first > bottom || first < 0) continue;
      const from = Math.max(first, top) - top;
      const to = Math.min(last, bottom) - top;
      let bar = this.bars[used];
      if (!bar) {
        bar = document.createElement('div');
        this.bars.push(bar);
        layer.appendChild(bar);
      }
      used++;
      bar.className = `block-bar block-${block.status}`;
      bar.style.top = `${from * metrics.cell + 1}px`;
      bar.style.height = `${Math.max(2, (to - from + 1) * metrics.cell - 2)}px`;
      bar.hidden = false;
    }
    for (let i = used; i < this.bars.length; i++) this.bars[i].hidden = true;
  }

  private publish() {
    const next = this.toolbar();
    const same =
      next === this.shown ||
      (next !== null &&
        this.shown !== null &&
        (Object.keys(next) as (keyof BlockToolbar)[]).every(
          (k) => next[k] === this.shown?.[k],
        ));
    if (same) return;
    this.shown = next;
    for (const listener of this.listeners) listener(next);
  }

  private toolbar(): BlockToolbar | null {
    const block = this.hovered ?? this.selected;
    const metrics = this.metrics();
    if (!block || !metrics || !this.enabled) return null;
    const buffer = this.term.buffer.active;
    const last = this.tracker.lastRow(block);
    const top = buffer.viewportY;
    if (last < top || block.prompt.line > top + this.term.rows - 1) return null;
    return {
      id: block.id,
      status: block.status,
      exitCode: block.exitCode,
      top: (Math.max(block.prompt.line, top) - top) * metrics.cell,
      canRerun: this.canRerun(block.id),
      hasOutput: block.status !== 'running' && outputRows(block) !== null,
    };
  }

  /** The duration of a command of two seconds or more, on its last row. */
  private label(block: Block) {
    if (block.duration === null || block.duration < LABEL_AFTER_MS) return;
    const cursor =
      this.term.buffer.active.baseY + this.term.buffer.active.cursorY;
    const marker = this.term.registerMarker(
      this.tracker.lastRow(block) - cursor,
    );
    if (!marker) return;
    const text = durationLabel(block.duration);
    const decoration = this.term.registerDecoration({
      marker,
      anchor: 'right',
      x: 1,
      width: Math.min(this.term.cols, text.length + 2),
      layer: 'top',
    });
    decoration?.onRender((element) => {
      element.classList.add('block-duration');
      element.textContent = text;
    });
    this.labels.set(block.id, { marker, decoration });
    marker.onDispose(() => this.unlabel(block.id));
  }

  private unlabel(id: number) {
    const label = this.labels.get(id);
    if (!label) return;
    this.labels.delete(id);
    label.decoration?.dispose();
    if (!label.marker.isDisposed) label.marker.dispose();
  }
}

// Live block views by session id, for the palette.
const views = new Map<string, () => BlockView | null>();

export function registerBlockView(id: string, get: () => BlockView | null) {
  views.set(id, get);
  return () => {
    if (views.get(id) === get) views.delete(id);
  };
}

export function blockViewOf(id: string): BlockView | null {
  return views.get(id)?.() ?? null;
}
