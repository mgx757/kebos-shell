// Smart command blocks: hand a failed command to the AI agent running in
// another tab, or copy a block as Markdown. Pure helpers, tested on their own.

/** Agents a tab can be running, by the command that started them. */
const AGENT =
  /^\s*(?:npx\s+(?:-y\s+)?)?(?:@[\w-]+\/)?(claude|codex|opencode|gemini|aider|qwen|cursor-agent|kecode)(?:\.exe|\.cmd|\.ps1)?(?:\s|$)/i;

/** The agent a command starts, such as `claude` for `claude --resume`; null
 * for any other command. */
export function agentOf(command: string): string | null {
  const match = AGENT.exec(command);
  return match ? match[1].toLowerCase() : null;
}

/** The most output a prompt carries: its end, where errors usually are. */
export const PROMPT_OUTPUT_MAX = 8000;

/** The end of `text`, at most `max` characters, cut at a line start. */
export function tail(text: string, max = PROMPT_OUTPUT_MAX): string {
  if (text.length <= max) return text;
  const cut = text.slice(text.length - max);
  const line = cut.indexOf('\n');
  return line >= 0 && line < cut.length - 1 ? cut.slice(line + 1) : cut;
}

/** A fence longer than any run of backticks in `text`. */
function fence(text: string) {
  const longest = Math.max(
    2,
    ...Array.from(text.matchAll(/`+/g), (m) => m[0].length),
  );
  return '`'.repeat(longest + 1);
}

export function codeBlock(text: string, lang = ''): string {
  const f = fence(text);
  return `${f}${lang}\n${text.replace(/\n+$/, '')}\n${f}`;
}

export interface FailedCommand {
  command: string;
  output: string | null;
  exitCode: number | null;
  folder: string | null;
  shell: string;
}

export interface PromptTexts {
  /** "{command}, {shell}, {folder}, {code}" filled in by the caller's `t`. */
  intro: string;
  outputHeading: string;
  outputCut: string;
  noOutput: string;
  ask: string;
}

/** The message an agent gets for a failed command. */
export function fixPrompt(failed: FailedCommand, texts: PromptTexts): string {
  const parts = [texts.intro, codeBlock(failed.command)];
  if (failed.output && failed.output.trim()) {
    const shown = tail(failed.output);
    parts.push(
      shown.length < failed.output.length
        ? `${texts.outputHeading} ${texts.outputCut}`
        : texts.outputHeading,
      codeBlock(shown),
    );
  } else {
    parts.push(texts.noOutput);
  }
  parts.push(texts.ask);
  return parts.join('\n\n');
}

/** A block as Markdown: the command, then its output. */
export function blockMarkdown(command: string, output: string | null): string {
  const lang = 'shell';
  const parts = [codeBlock(command, lang)];
  if (output && output.trim()) parts.push(codeBlock(output));
  return parts.join('\n\n');
}

export interface AgentTab {
  id: string;
  agent: string;
  folder: string | null;
}

/** The agent tab to send to: one in the same folder first, then any. */
export function pickAgentTab(
  tabs: AgentTab[],
  folder: string | null,
): AgentTab | null {
  const same = (a: string | null, b: string | null) =>
    !!a &&
    !!b &&
    a.replace(/[\\/]+$/, '').toLowerCase() ===
      b.replace(/[\\/]+$/, '').toLowerCase();
  return tabs.find((t) => same(t.folder, folder)) ?? tabs[0] ?? null;
}
