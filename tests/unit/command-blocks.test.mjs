import test from 'node:test';
import assert from 'node:assert/strict';
import {
  BlockTracker,
  MAX_COMMAND,
  blockLastRow,
  canRerun,
  durationLabel,
  nextPrompt,
  outputRows,
} from '../../src/commandBlocks.ts';

// A tiny terminal: lines of text, a cursor, and markers that move up and are
// disposed when their line is trimmed from the top.
class FakeTerm {
  lines = [''];
  row = 0;
  col = 0;
  time = 0;
  markers = new Set();

  write(text) {
    for (const ch of text) {
      if (ch === '\n') {
        this.row++;
        this.col = 0;
        while (this.lines.length <= this.row) this.lines.push('');
      } else {
        const line = this.lines[this.row].padEnd(this.col);
        this.lines[this.row] =
          line.slice(0, this.col) + ch + line.slice(this.col + 1);
        this.col++;
      }
    }
  }

  trim(count) {
    this.lines.splice(0, count);
    this.row -= count;
    for (const marker of [...this.markers]) {
      marker.line -= count;
      if (marker.line < 0) marker.dispose();
    }
  }

  host() {
    return {
      mark: (offset = 0) => {
        const listeners = [];
        const marker = {
          line: this.row + offset,
          isDisposed: false,
          dispose: () => {
            if (marker.isDisposed) return;
            marker.isDisposed = true;
            this.markers.delete(marker);
            listeners.forEach((l) => l());
          },
          onDispose: (l) => {
            listeners.push(l);
            return { dispose() {} };
          },
        };
        this.markers.add(marker);
        return marker;
      },
      cursor: () => ({ row: this.row, col: this.col }),
      read: (from, to) => {
        if (!to)
          return {
            text: this.lines[from.row].slice(from.col),
            lastRow: from.row,
          };
        const parts = [];
        for (let r = from.row; r <= to.row; r++) {
          const line = this.lines[r] ?? '';
          parts.push(
            line.slice(
              r === from.row ? from.col : 0,
              r === to.row ? to.col : undefined,
            ),
          );
        }
        return { text: parts.join('\n'), lastRow: to.row };
      },
      now: () => this.time,
    };
  }
}

function setup() {
  const term = new FakeTerm();
  const events = { ended: [], removed: [] };
  const tracker = new BlockTracker(term.host(), {
    ended: (b) => events.ended.push(b),
    removed: (b) => events.removed.push(b),
  });
  // PowerShell: D;code A <prompt> B, then C after Enter.
  const prompt = (code) => {
    if (code !== undefined) tracker.handle(code === null ? 'D' : `D;${code}`);
    tracker.handle('A');
    term.write('PS> ');
    tracker.handle('B');
  };
  const run = (command, output, ms = 10, code = 0) => {
    term.write(`${command}\n`);
    tracker.handle('C');
    term.write(output);
    term.time += ms;
    prompt(code);
  };
  return { term, tracker, events, prompt, run };
}

test('a normal command makes a green block with its command and output', () => {
  const { tracker, prompt, run, events } = setup();
  prompt();
  run('  dir  ', 'a\nb\n', 120);
  assert.equal(tracker.blocks.length, 1);
  const [block] = tracker.blocks;
  assert.equal(block.command, 'dir');
  assert.equal(block.status, 'success');
  assert.equal(block.exitCode, 0);
  assert.equal(block.duration, 120);
  assert.deepEqual(outputRows(block), [1, 2]);
  assert.equal(blockLastRow(block), 2);
  assert.deepEqual(events.ended, [block]);
});

test('a failed command keeps its exit code', () => {
  const { tracker, prompt, run } = setup();
  prompt();
  run('cmd /c exit 2', '', 5, 2);
  const [block] = tracker.blocks;
  assert.equal(block.status, 'failed');
  assert.equal(block.exitCode, 2);
  assert.equal(block.command, 'cmd /c exit 2');
});

test('cmd has no start mark and no exit code: the block stays neutral', () => {
  const { term, tracker } = setup();
  const cmdPrompt = () => {
    tracker.handle('D');
    tracker.handle('A');
    term.write('C:\\>');
    tracker.handle('B');
  };
  cmdPrompt();
  term.write('echo hi\nhi\n\n');
  cmdPrompt();
  assert.equal(tracker.blocks.length, 1);
  const [block] = tracker.blocks;
  assert.equal(block.command, 'echo hi');
  assert.equal(block.status, 'done');
  assert.equal(block.exitCode, null);
  assert.equal(block.duration, null);
  assert.deepEqual(outputRows(block), [1, 2]);
  // An empty Enter in cmd makes no block.
  term.write('\n');
  cmdPrompt();
  assert.equal(tracker.blocks.length, 1);
});

test('an interactive program is one block for its whole run', () => {
  const { term, tracker, prompt } = setup();
  prompt();
  term.write('claude\n');
  tracker.handle('C');
  for (let i = 0; i < 50; i++) term.write(`frame ${i}\n`);
  term.time += 60_000;
  assert.equal(tracker.running?.command, 'claude');
  prompt(0);
  assert.equal(tracker.blocks.length, 1);
  assert.equal(tracker.blocks[0].duration, 60_000);
  assert.deepEqual(outputRows(tracker.blocks[0]), [1, 50]);
});

test('a start mark before the line feed starts the output on the next line', () => {
  const { term, tracker, prompt } = setup();
  prompt();
  term.write('dir');
  tracker.handle('C');
  term.write('\n');
  tracker.lineFeed();
  term.write('a\n');
  tracker.lineFeed();
  prompt(0);
  const [block] = tracker.blocks;
  assert.equal(block.command, 'dir');
  assert.deepEqual(outputRows(block), [1, 1]);
});

test('a command with no output is just its command line', () => {
  const { tracker, prompt, run } = setup();
  prompt();
  run('cd ..', '');
  const [block] = tracker.blocks;
  assert.equal(block.output, null);
  assert.equal(outputRows(block), null);
  assert.equal(tracker.lastRow(block), block.prompt.line);
  assert.equal(tracker.blockAt(0), block);
});

test('an empty line in PowerShell makes no block', () => {
  const { term, tracker, prompt } = setup();
  prompt();
  term.write('\n');
  prompt(0);
  assert.equal(tracker.blocks.length, 0);
});

test('the command text is capped', () => {
  const { tracker, prompt, run } = setup();
  prompt();
  run('x'.repeat(MAX_COMMAND + 50), '');
  assert.equal(tracker.blocks[0].command.length, MAX_COMMAND);
});

test('blocks whose lines leave the scrollback are dropped with their markers', () => {
  const { term, tracker, prompt, run, events } = setup();
  prompt();
  run('one', 'a\n');
  run('two', 'b\n');
  assert.equal(tracker.blocks.length, 2);
  const [first, second] = tracker.blocks;
  term.trim(1);
  assert.deepEqual(tracker.blocks, [second]);
  assert.deepEqual(events.removed, [first]);
  assert.ok(first.prompt.isDisposed && first.end.isDisposed);
  assert.ok(first.output.isDisposed);
  assert.equal(second.prompt.line, 1);
});

test('rerun works only at an empty prompt of a live session', () => {
  const { term, tracker, prompt, run } = setup();
  prompt();
  run('dir', 'a\n');
  const [block] = tracker.blocks;
  assert.equal(canRerun(tracker, block, true), true);
  assert.equal(canRerun(tracker, block, false), false);
  // Busy: a command is running.
  term.write('ping\n');
  tracker.handle('C');
  assert.equal(canRerun(tracker, block, true), false);
  prompt(0);
  assert.equal(canRerun(tracker, block, true), true);
  // Something typed at the prompt.
  term.write('git');
  assert.equal(canRerun(tracker, block, true), false);
});

test('prompt rows and jumping between them', () => {
  const { tracker, prompt, run } = setup();
  prompt();
  run('one', 'a\n');
  run('two', 'b\nc\n');
  assert.deepEqual(tracker.promptRows(), [0, 2, 5]);
  assert.equal(nextPrompt([0, 2, 5], 5, -1), 2);
  assert.equal(nextPrompt([0, 2, 5], 0, -1), null);
  assert.equal(nextPrompt([0, 2, 5], 2, 1), 5);
  assert.equal(nextPrompt([0, 2, 5], 5, 1), null);
});

test('durations read short', () => {
  assert.equal(durationLabel(2_400), '2.4s');
  assert.equal(durationLabel(65_000), '1m 05s');
  assert.equal(durationLabel(3_720_000), '1h 02m');
});

test('erased rows take the blocks that start on them, so cls leaves no marks', () => {
  const { tracker, prompt, run, events } = setup();
  prompt();
  run('one', 'a\n');
  run('two', 'b\n');
  run('cls', '');
  assert.equal(tracker.blocks.length, 3);
  const [first, second, third] = tracker.blocks;
  // Only the rows from the second block on were erased.
  tracker.erased(second.prompt.line, Infinity);
  assert.deepEqual(tracker.blocks, [first]);
  assert.deepEqual(events.removed, [second, third]);
  assert.ok(second.prompt.isDisposed && third.prompt.isDisposed);
  // The scrollback above a row.
  tracker.erased(-Infinity, first.prompt.line + 1);
  assert.deepEqual(tracker.blocks, []);
});

test('a block still running when the screen is cleared is dropped and the next one works', () => {
  const { tracker, prompt, term } = setup();
  prompt();
  term.write('cls\n');
  tracker.handle('C');
  tracker.erased(0, Infinity);
  assert.equal(tracker.running, null);
  prompt(0);
  term.write('dir\n');
  tracker.handle('C');
  term.write('x\n');
  prompt(0);
  assert.equal(tracker.blocks.length, 1);
  assert.equal(tracker.blocks[0].command, 'dir');
  assert.equal(tracker.blocks[0].status, 'success');
});
