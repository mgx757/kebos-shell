import test from 'node:test';
import assert from 'node:assert/strict';
import {
  PROMPT_OUTPUT_MAX,
  agentOf,
  blockMarkdown,
  codeBlock,
  fixPrompt,
  pickAgentTab,
  tail,
} from '../../src/askAgent.ts';

test('the agent a command starts', () => {
  assert.equal(agentOf('claude'), 'claude');
  assert.equal(agentOf('  claude --resume'), 'claude');
  assert.equal(agentOf('codex.cmd exec'), 'codex');
  assert.equal(agentOf('npx -y @openai/codex'), 'codex');
  assert.equal(agentOf('opencode'), 'opencode');
  assert.equal(agentOf('Gemini'), 'gemini');
  assert.equal(agentOf('claudette'), null);
  assert.equal(agentOf('echo claude'), null);
  assert.equal(agentOf('npm test'), null);
  assert.equal(agentOf(''), null);
});

test('long output keeps its end, from a line start', () => {
  assert.equal(tail('short'), 'short');
  const long = `${'x'.repeat(PROMPT_OUTPUT_MAX)}\nlast line\n`;
  const cut = tail(long);
  assert.ok(cut.length <= PROMPT_OUTPUT_MAX);
  assert.ok(cut.endsWith('last line\n'));
  assert.equal(tail('aaaa\nbb\ncc', 6), 'bb\ncc');
});

test('a code block fence is longer than any backticks inside', () => {
  assert.equal(codeBlock('dir'), '```\ndir\n```');
  assert.equal(codeBlock('a ``` b'), '````\na ``` b\n````');
  assert.equal(codeBlock('x\n\n', 'shell'), '```shell\nx\n```');
});

const texts = {
  intro: 'INTRO',
  outputHeading: 'OUTPUT',
  outputCut: '(CUT)',
  noOutput: 'NONE',
  ask: 'ASK',
};

test('the fix prompt has the command, the output and the request', () => {
  const prompt = fixPrompt(
    {
      command: 'npm test',
      output: 'Error: boom\n',
      exitCode: 1,
      folder: 'C:\\p',
      shell: 'powershell',
    },
    texts,
  );
  assert.equal(
    prompt,
    'INTRO\n\n```\nnpm test\n```\n\nOUTPUT\n\n```\nError: boom\n```\n\nASK',
  );
  const silent = fixPrompt(
    { command: 'x', output: '  ', exitCode: 2, folder: null, shell: 'cmd' },
    texts,
  );
  assert.ok(silent.includes('NONE') && !silent.includes('OUTPUT'));
  const big = fixPrompt(
    {
      command: 'x',
      output: 'a\n'.repeat(PROMPT_OUTPUT_MAX),
      exitCode: 1,
      folder: null,
      shell: 'cmd',
    },
    texts,
  );
  assert.ok(big.includes('OUTPUT (CUT)'));
});

test('a block as Markdown', () => {
  assert.equal(
    blockMarkdown('dir', 'a\nb\n'),
    '```shell\ndir\n```\n\n```\na\nb\n```',
  );
  assert.equal(blockMarkdown('cls', null), '```shell\ncls\n```');
});

test('an agent tab in the same folder is chosen first', () => {
  const tabs = [
    { id: '1', agent: 'codex', folder: 'C:\\other' },
    { id: '2', agent: 'claude', folder: 'C:\\Work\\App\\' },
  ];
  assert.equal(pickAgentTab(tabs, 'c:\\work\\app')?.id, '2');
  assert.equal(pickAgentTab(tabs, 'D:\\x')?.id, '1');
  assert.equal(pickAgentTab([], 'C:\\'), null);
});
