// Pure helpers of the agents board (AgentsPage.tsx), tested on their own.
import type { BoardTask, ChangedFile, CommandState } from './types';

export type Column = 'needs' | 'working' | 'ready';

/**
 * Where an open task stands: its agent asks for something, works, or has
 * stopped with work to look at. A shell that has not started its agent yet has
 * no command state, which counts as working.
 */
export function columnOf(
  task: BoardTask,
  asked: boolean,
  command: CommandState['state'] | undefined,
): Column {
  if (!task.sessionId) return 'ready';
  if (asked) return 'needs';
  return command === 'waiting' || command === 'success' || command === 'failed'
    ? 'ready'
    : 'working';
}

/** Lines added and removed over all files; binary files count none. */
export function totals(files: ChangedFile[]): [number, number] {
  return files.reduce<[number, number]>(
    ([added, removed], file) => [
      added + (file.added ?? 0),
      removed + (file.removed ?? 0),
    ],
    [0, 0],
  );
}

/** The other open tasks given to another agent together with this one. */
export function siblings(task: BoardTask, tasks: BoardTask[]): BoardTask[] {
  return tasks.filter(
    (other) =>
      other.id !== task.id &&
      other.group === task.group &&
      other.state === 'open',
  );
}

const DAY = 24 * 60 * 60;
/** How long a discarded task can be brought back (`agent_tasks.rs`). */
export const KEPT_DAYS = 7;

/** Whole days left to bring a discarded task back, never less than one. */
export function daysLeft(endedAt: number, nowMs: number): number {
  const left = endedAt + KEPT_DAYS * DAY - nowMs / 1000;
  return Math.max(1, Math.ceil(left / DAY));
}
