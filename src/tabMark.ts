import type { CommandState } from './types';

/**
 * The one coloured dot a tab shows.
 * - `attention`: red, an approval or a request, until the tab gets input.
 * - `working`: orange, pulsing.
 * - `finished`: green with a soft ring, a long run ended out of sight.
 * - `idle`: green: idle, finished, or at the prompt.
 */
export type TabDot = 'attention' | 'working' | 'finished' | 'idle';

const RANK: Record<TabDot, number> = {
  attention: 3,
  working: 2,
  finished: 1,
  idle: 0,
};

/**
 * What a tab's dot shows, from an open attention request, its command state
 * and whether it finished out of sight. Red hides orange and green.
 */
export function tabDot(
  asked: boolean,
  command: CommandState['state'] | undefined,
  unseen: boolean,
): TabDot {
  if (asked) return 'attention';
  if (command === 'running') return 'working';
  if (command === 'waiting' && unseen) return 'finished';
  return 'idle';
}

/** The single highest-priority dot among a group's tabs. */
export function topDot(dots: TabDot[]): TabDot {
  let top: TabDot = 'idle';
  for (const dot of dots) if (RANK[dot] > RANK[top]) top = dot;
  return top;
}
