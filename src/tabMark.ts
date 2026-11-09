import type { CommandState } from './types';

/** The one mark a tab shows. "waiting" is the green ✓ "Finished, waiting for
 * you"; "success" is the ✓ of a command that ended. */
export type TabMark =
  | 'attention'
  | 'running'
  | 'failed'
  | 'waiting'
  | 'success';

const RANK: Record<TabMark, number> = {
  attention: 4,
  running: 3,
  failed: 2,
  waiting: 1,
  success: 1,
};

/**
 * What a tab shows, from an open attention request and its command state.
 * Priority: "!" > ⟳ > ✕ > ✓. A "!" hides every other mark, and a new one
 * replaces ✓ and ✕ at once.
 */
export function tabMark(
  asked: boolean,
  command: CommandState['state'] | undefined,
): TabMark | null {
  if (asked) return 'attention';
  return command === undefined || command === 'idle' ? null : command;
}

/** The single highest-priority mark among a group's tabs. */
export function topMark(marks: (TabMark | null)[]): TabMark | null {
  let top: TabMark | null = null;
  for (const mark of marks)
    if (mark && (!top || RANK[mark] > RANK[top])) top = mark;
  return top;
}
