// Command blocks: each command and its output, built from the OSC 133 marks the
// shell integration writes (A prompt, B input, C start, D;exit). Pure: the
// terminal is reached through `BlockHost`, so the state machine can be tested.

/** The part of an xterm marker the tracker uses. */
export interface MarkerLike {
  readonly line: number;
  readonly isDisposed: boolean;
  dispose(): void;
  onDispose(listener: () => void): { dispose(): void };
}

/** A cell in the buffer; `row` counts from the top of the scrollback. */
export interface Pos {
  row: number;
  col: number;
}

export interface BlockHost {
  /** A marker on the cursor's row plus `offset` rows; none in the alternate
   * buffer or when that row is outside the buffer. */
  mark(offset?: number): MarkerLike | undefined;
  cursor(): Pos;
  /** The text from `from` up to `to`. With no `to`, to the end of the logical
   * (wrapped) line that `from` is on. `lastRow` is the last row read. */
  read(from: Pos, to?: Pos): { text: string; lastRow: number };
  now(): number;
}

/** `done`: the command ended without an exit code (cmd). */
export type BlockStatus = 'running' | 'success' | 'failed' | 'done';

export interface Block {
  readonly id: number;
  command: string;
  status: BlockStatus;
  exitCode: number | null;
  /** When the command started (ms), if the shell marked the start. */
  startedAt: number | null;
  duration: number | null;
  /** The prompt's first row. */
  prompt: MarkerLike;
  /** The first row of output; null when the command printed nothing. */
  output: MarkerLike | null;
  /** The row the end mark came on, and its column. */
  end: MarkerLike | null;
  endCol: number;
}

/** The longest command text kept. */
export const MAX_COMMAND = 2000;
/** Commands this long or longer show their duration. */
export const LABEL_AFTER_MS = 2000;

export interface BlockEvents {
  changed?(): void;
  /** A command started running (its start mark came). */
  started?(block: Block): void;
  ended?(block: Block): void;
  removed?(block: Block): void;
}

type Phase = 'idle' | 'prompt' | 'input' | 'running';

export function cleanCommand(text: string): string {
  return text.trim().slice(0, MAX_COMMAND);
}

export class BlockTracker {
  readonly blocks: Block[] = [];
  private host: BlockHost;
  private events: BlockEvents;
  private phase: Phase = 'idle';
  private promptMark: MarkerLike | null = null;
  private inputAt: Pos | null = null;
  private current: Block | null = null;
  /** The start mark came before the cursor left the command line. */
  private outputNext = false;
  private nextId = 1;

  constructor(host: BlockHost, events: BlockEvents = {}) {
    this.host = host;
    this.events = events;
  }

  /** One OSC 133 payload, such as `A`, `C` or `D;1`. */
  handle(payload: string): void {
    const [kind, code] = payload.split(';');
    if (kind === 'A') this.prompt();
    else if (kind === 'B') this.input();
    else if (kind === 'C') this.start();
    else if (kind === 'D') this.finish(parseCode(code));
  }

  /** At a prompt with nothing typed after it: a rerun may write there. */
  atEmptyPrompt(): boolean {
    if (this.phase !== 'input' || !this.inputAt) return false;
    const cursor = this.host.cursor();
    return cursor.row === this.inputAt.row && cursor.col === this.inputAt.col;
  }

  get running(): Block | null {
    return this.current;
  }

  /** The last row of a block's output, or of its command when it printed
   * nothing; a running block reaches the cursor. */
  lastRow(block: Block): number {
    if (block.status === 'running') return this.host.cursor().row;
    return blockLastRow(block);
  }

  /** The block that covers a row, if any. */
  blockAt(row: number): Block | null {
    for (let i = this.blocks.length - 1; i >= 0; i--) {
      const block = this.blocks[i];
      if (block.prompt.line <= row && row <= this.lastRow(block)) return block;
      if (block.prompt.line < row) break;
    }
    return null;
  }

  /** Rows of every prompt, oldest first, including the one being typed at. */
  promptRows(): number[] {
    const rows = this.blocks.map((b) => b.prompt.line);
    const mark = this.promptMark;
    if (mark && !mark.isDisposed && rows[rows.length - 1] !== mark.line)
      rows.push(mark.line);
    return rows;
  }

  /** The screen rows from `from` up to `to` were erased (a `cls` or a
   * scrollback clear): the blocks that start there go with them. */
  erased(from: number, to: number): void {
    for (const block of [...this.blocks]) {
      const line = block.prompt.line;
      if (line >= from && line < to) this.remove(block);
    }
  }

  dispose(): void {
    for (const block of [...this.blocks]) this.remove(block);
    this.promptMark?.dispose();
    this.promptMark = null;
  }

  private prompt() {
    // A prompt with no end mark before it: the command's end is unknown.
    if (this.current) this.finish(null);
    this.promptMark?.dispose();
    this.promptMark = this.host.mark() ?? null;
    this.inputAt = null;
    this.phase = 'prompt';
  }

  private input() {
    if (!this.promptMark || this.promptMark.isDisposed)
      this.promptMark = this.host.mark() ?? null;
    this.inputAt = this.host.cursor();
    this.phase = 'input';
    this.events.changed?.();
  }

  private start() {
    if (this.phase !== 'input' || !this.inputAt || !this.promptMark) return;
    const cursor = this.host.cursor();
    const { text } = this.host.read(this.inputAt, cursor);
    // ConPTY can send the start mark before the line feed after the command;
    // the output then starts at the next line feed.
    const output = cursor.col > 0 ? null : (this.host.mark() ?? null);
    if (!output && cursor.col === 0) return;
    this.open(cleanCommand(text), output, this.host.now());
    this.outputNext = output === null;
    this.phase = 'running';
    if (this.current) this.events.started?.(this.current);
  }

  /** The terminal moved to a new line. */
  lineFeed(): void {
    const block = this.current;
    if (!this.outputNext || !block) return;
    this.outputNext = false;
    block.output = this.host.mark() ?? null;
    if (block.output) this.watch(block, block.output);
  }

  private finish(code: number | null) {
    if (this.phase === 'input' && this.inputAt && this.promptMark) {
      // No start mark (cmd, or an empty line): the command is the input line.
      const { text, lastRow } = this.host.read(this.inputAt);
      const command = cleanCommand(text);
      this.phase = 'idle';
      if (!command) {
        this.events.changed?.();
        return;
      }
      const cursor = this.host.cursor();
      const first = lastRow + 1;
      const hasOutput =
        first < cursor.row || (first === cursor.row && cursor.col > 0);
      const output = hasOutput
        ? (this.host.mark(first - cursor.row) ?? null)
        : null;
      this.open(command, output, null);
    }
    const block = this.current;
    this.phase = 'idle';
    this.outputNext = false;
    if (!block) return;
    this.current = null;
    const cursor = this.host.cursor();
    block.end = this.host.mark() ?? null;
    block.endCol = cursor.col;
    if (block.output && !block.end) {
      this.remove(block);
      return;
    }
    // The cursor never left the row the output would start on: nothing was
    // printed, so the block is only its command.
    const output = block.output;
    if (output && block.end && blockLastRow(block) < output.line) {
      block.output = null;
      output.dispose();
    }
    block.exitCode = code;
    block.status = code === null ? 'done' : code === 0 ? 'success' : 'failed';
    block.duration =
      block.startedAt === null
        ? null
        : Math.max(0, this.host.now() - block.startedAt);
    if (block.end) this.watch(block, block.end);
    this.events.ended?.(block);
    this.events.changed?.();
  }

  private open(
    command: string,
    output: MarkerLike | null,
    startedAt: number | null,
  ) {
    const prompt = this.promptMark;
    if (!prompt) return;
    this.promptMark = null;
    this.inputAt = null;
    const block: Block = {
      id: this.nextId++,
      command,
      status: 'running',
      exitCode: null,
      startedAt,
      duration: null,
      prompt,
      output,
      end: null,
      endCol: 0,
    };
    this.blocks.push(block);
    this.current = block;
    this.watch(block, prompt);
    if (output) this.watch(block, output);
    this.events.changed?.();
  }

  /** When a block's row leaves the scrollback, the whole block goes. */
  private watch(block: Block, marker: MarkerLike) {
    marker.onDispose(() => {
      // A marker the block dropped on purpose is no longer one of its own.
      if (
        marker === block.prompt ||
        marker === block.output ||
        marker === block.end
      )
        this.remove(block);
    });
  }

  private remove(block: Block) {
    const index = this.blocks.indexOf(block);
    if (index < 0) return;
    this.blocks.splice(index, 1);
    if (this.current === block) {
      this.current = null;
      this.phase = 'idle';
    }
    for (const marker of [block.prompt, block.output, block.end])
      if (marker && !marker.isDisposed) marker.dispose();
    this.events.removed?.(block);
    this.events.changed?.();
  }
}

function parseCode(code: string | undefined): number | null {
  if (code === undefined || code === '' || !/^-?\d{1,10}$/.test(code))
    return null;
  return Number(code);
}

/** The last row of a finished block: the end mark's row, or the row above it
 * when the end mark came at the start of a line. */
export function blockLastRow(block: Block): number {
  const end = block.end;
  const output = block.output && !block.output.isDisposed ? block.output : null;
  if (!end) return output ? output.line : block.prompt.line;
  const last = block.endCol > 0 ? end.line : end.line - 1;
  return Math.max(block.prompt.line, last);
}

/** The output rows of a finished block, [first, last], or null when empty. */
export function outputRows(block: Block): [number, number] | null {
  const output = block.output;
  if (!output || output.isDisposed) return null;
  const last = blockLastRow(block);
  return last >= output.line ? [output.line, last] : null;
}

/** Whether Rerun may write the command now. */
export function canRerun(
  tracker: Pick<BlockTracker, 'atEmptyPrompt' | 'running'>,
  block: Block,
  live: boolean,
): boolean {
  return (
    live &&
    block.command !== '' &&
    tracker.running === null &&
    tracker.atEmptyPrompt()
  );
}

/** A duration as the label shows it: `2.4s`, `1m 05s`, `1h 02m`. */
export function durationLabel(ms: number): string {
  const seconds = ms / 1000;
  if (seconds < 60) return `${seconds.toFixed(1)}s`;
  const whole = Math.floor(seconds);
  const m = Math.floor(whole / 60);
  if (m < 60) return `${m}m ${String(whole % 60).padStart(2, '0')}s`;
  return `${Math.floor(m / 60)}h ${String(m % 60).padStart(2, '0')}m`;
}

/** The prompt row before or after row `from`. */
export function nextPrompt(
  rows: readonly number[],
  from: number,
  direction: -1 | 1,
): number | null {
  if (direction < 0) {
    for (let i = rows.length - 1; i >= 0; i--)
      if (rows[i] < from) return rows[i];
    return null;
  }
  for (const row of rows) if (row > from) return row;
  return null;
}
