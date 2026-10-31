// Shared by bench-core.mjs and bench-ui.mjs.
export const median = (values) => {
  const sorted = [...values].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2
    ? sorted[middle]
    : (sorted[middle - 1] + sorted[middle]) / 2;
};

/** Median of every numeric field across runs; other fields come from the first run. */
export function summarize(samples) {
  const result = { ...samples[0], runs: samples.length };
  for (const [key, value] of Object.entries(samples[0])) {
    if (typeof value === 'number')
      result[key] = median(samples.map((s) => s[key]));
  }
  result.samples = samples;
  return result;
}
