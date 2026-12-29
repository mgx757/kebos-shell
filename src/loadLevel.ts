export type LoadLevel = 'normal' | 'high' | 'critical';

/** How a usage meter is coloured: white, orange from 70%, red above 90%. */
export function loadLevel(percent: number): LoadLevel {
  if (percent > 90) return 'critical';
  return percent >= 70 ? 'high' : 'normal';
}
