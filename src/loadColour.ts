/** Where a usage meter is fully orange and fully red, in percent. */
const ORANGE_AT = 70;
const RED_AT = 95;

/**
 * The colour of a usage meter at one point of its 0–100 scale: white at 0,
 * warming to orange, then to red at 95. The three ends come from the theme.
 */
export function loadColour(percent: number): string {
  const mix = (from: string, to: string, share: number) =>
    `color-mix(in oklab, var(--load-${to}) ${Math.round(share * 100)}%, var(--load-${from}))`;
  if (percent <= ORANGE_AT)
    return mix('low', 'middle', Math.max(0, percent) / ORANGE_AT);
  return mix(
    'middle',
    'high',
    Math.min(1, (percent - ORANGE_AT) / (RED_AT - ORANGE_AT)),
  );
}
