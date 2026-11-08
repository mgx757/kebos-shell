/**
 * Tab groups in the split layouts. With n panels, tabs k·n … k·n+n−1 form
 * group k, and panel i of the shown group is its i-th tab. Groups come from
 * the tab order alone, so nothing about them is stored.
 */

/** How many distinct group tints there are; they repeat after this. */
export const GROUP_TINTS = 6;

/** The group of the tab at `index`, for `size` panels. */
export const groupOf = (index: number, size: number) =>
  Math.floor(index / size);

/** A single panel has no groups. */
export const groupCount = (tabs: number, size: number) =>
  size > 1 ? Math.ceil(tabs / size) : 0;

/** Keeps a group number within the groups that exist. */
export const clampGroup = (group: number, tabs: number, size: number) =>
  Math.max(0, Math.min(group, groupCount(tabs, size) - 1));

/** The tabs of every group, in order. */
export function groupsOf<T>(tabs: readonly T[], size: number): T[][] {
  const groups: T[][] = [];
  for (let start = 0; start < tabs.length; start += size)
    groups.push(tabs.slice(start, start + size));
  return groups;
}

/** What the four panel slots show for one group; unused slots are null. */
export function groupPanes(
  tabs: readonly string[],
  group: number,
  size: number,
): (string | null)[] {
  return [0, 1, 2, 3].map((slot) =>
    slot < size ? (tabs[group * size + slot] ?? null) : null,
  );
}

/**
 * Where a new tab goes: the first free slot of the shown group, or, when the
 * group is full, the end, whose group is then shown. Closing a tab shifts the
 * later ones, so only the last group ever has a free slot.
 */
export function placeNew(tabs: number, shown: number, size: number) {
  const free = tabs < (shown + 1) * size && tabs >= shown * size;
  return { index: tabs, group: free ? shown : groupOf(tabs, size) };
}

/** Swaps two tabs' places; the order is unchanged if either is missing. */
export function swapTabs(
  tabs: readonly string[],
  a: string,
  b: string,
): string[] {
  const order = [...tabs];
  const i = order.indexOf(a);
  const j = order.indexOf(b);
  if (i < 0 || j < 0) return order;
  order[i] = b;
  order[j] = a;
  return order;
}

/**
 * Closes a tab; the later tabs shift left, so groups stay full from the left.
 * Returns the new order and the tab to focus: the focused one if it is still
 * open, otherwise the one that took the closed tab's place, or the one before.
 */
export function closeTab(
  tabs: readonly string[],
  id: string,
  focused: string | null,
) {
  const at = tabs.indexOf(id);
  const order = tabs.filter((tab) => tab !== id);
  if (focused !== id && focused !== null && order.includes(focused))
    return { tabs: order, focus: focused };
  return {
    tabs: order,
    focus: order[Math.min(Math.max(at, 0), order.length - 1)] ?? null,
  };
}
