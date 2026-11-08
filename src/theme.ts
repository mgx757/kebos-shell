import type { ITheme } from '@xterm/xterm';
import type { Settings } from './types';

/** The ids of the built-in terminal colour schemes. */
export const builtInSchemeIds = [
  'ink',
  'paper',
  'one-dark',
  'solarized-dark',
  'solarized-light',
  'dracula',
] as const;
export type BuiltInSchemeId = (typeof builtInSchemeIds)[number];

/** An imported scheme: 16 ANSI colours plus four, all `#rrggbb`. */
export interface CustomScheme {
  name: string;
  background: string;
  foreground: string;
  cursor: string;
  selection: string;
  /** black, red, green, yellow, blue, purple, cyan, white, then the bright ones. */
  ansi: string[];
}

const hex = /^#[0-9a-fA-F]{6}$/;

function scheme(
  background: string,
  foreground: string,
  cursor: string,
  selection: string,
  ansi: string[],
): CustomScheme {
  return { name: '', background, foreground, cursor, selection, ansi };
}

export const builtIn: Record<BuiltInSchemeId, CustomScheme> = {
  ink: scheme('#07080b', '#e9e4da', '#ffb020', '#4a3a1a', [
    '#1b1f28',
    '#ff7a68',
    '#93d79a',
    '#ffc657',
    '#86acff',
    '#d6a2ff',
    '#74d4cf',
    '#e9e4da',
    '#77726a',
    '#ffa193',
    '#b5e8b9',
    '#ffdb8f',
    '#afc8ff',
    '#e6c4ff',
    '#a0e8e4',
    '#ffffff',
  ]),
  paper: scheme('#faf8f3', '#14161c', '#8f5600', '#e8d3a8', [
    '#14161c',
    '#b3261e',
    '#17692a',
    '#8a5a00',
    '#1f4fb0',
    '#7a3fa8',
    '#0f6b6b',
    '#d6cfbe',
    '#57524a',
    '#d4403a',
    '#228a3a',
    '#9a5800',
    '#3a6bd4',
    '#9a5cc8',
    '#198a8a',
    '#f2eee6',
  ]),
  'one-dark': scheme('#282c34', '#abb2bf', '#528bff', '#3e4451', [
    '#282c34',
    '#e06c75',
    '#98c379',
    '#e5c07b',
    '#61afef',
    '#c678dd',
    '#56b6c2',
    '#abb2bf',
    '#5c6370',
    '#e06c75',
    '#98c379',
    '#e5c07b',
    '#61afef',
    '#c678dd',
    '#56b6c2',
    '#ffffff',
  ]),
  'solarized-dark': scheme('#002b36', '#839496', '#93a1a1', '#073642', [
    '#073642',
    '#dc322f',
    '#859900',
    '#b58900',
    '#268bd2',
    '#d33682',
    '#2aa198',
    '#eee8d5',
    '#002b36',
    '#cb4b16',
    '#586e75',
    '#b58900',
    '#839496',
    '#6c71c4',
    '#93a1a1',
    '#fdf6e3',
  ]),
  'solarized-light': scheme('#fdf6e3', '#657b83', '#586e75', '#eee8d5', [
    '#073642',
    '#dc322f',
    '#859900',
    '#b58900',
    '#268bd2',
    '#d33682',
    '#2aa198',
    '#eee8d5',
    '#002b36',
    '#cb4b16',
    '#586e75',
    '#8a6500',
    '#839496',
    '#6c71c4',
    '#93a1a1',
    '#fdf6e3',
  ]),
  dracula: scheme('#282a36', '#f8f8f2', '#f8f8f2', '#44475a', [
    '#21222c',
    '#ff5555',
    '#50fa7b',
    '#f1fa8c',
    '#bd93f9',
    '#ff79c6',
    '#8be9fd',
    '#f8f8f2',
    '#6272a4',
    '#ff6e6e',
    '#69ff94',
    '#ffffa5',
    '#d6acff',
    '#ff92df',
    '#a4ffff',
    '#ffffff',
  ]),
};

/** Windows Terminal's key for each ANSI colour, in xterm's order. */
const wtKeys = [
  'black',
  'red',
  'green',
  'yellow',
  'blue',
  'purple',
  'cyan',
  'white',
  'brightBlack',
  'brightRed',
  'brightGreen',
  'brightYellow',
  'brightBlue',
  'brightPurple',
  'brightCyan',
  'brightWhite',
] as const;

/**
 * Reads one Windows Terminal colour scheme (the object in `schemes`, or a file
 * holding just that object). Returns the scheme, or `null` when it lacks a
 * name, any of the 16 colours, or a background, foreground, cursor or
 * selection in `#rrggbb` form.
 */
export function parseWindowsTerminalScheme(text: string): CustomScheme | null {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return null;
  }
  // A whole settings file holds a list; take its first scheme.
  if (value && typeof value === 'object' && 'schemes' in value) {
    const list = (value as { schemes: unknown }).schemes;
    value = Array.isArray(list) ? list[0] : null;
  }
  if (!value || typeof value !== 'object') return null;
  const o = value as Record<string, unknown>;
  const colour = (key: string) =>
    typeof o[key] === 'string' && hex.test(o[key] as string)
      ? (o[key] as string).toLowerCase()
      : null;
  const name = typeof o.name === 'string' ? o.name.trim() : '';
  const background = colour('background');
  const foreground = colour('foreground');
  const cursor = colour('cursorColor');
  const selection = colour('selectionBackground');
  const ansi = wtKeys.map(colour);
  if (
    !name ||
    name.length > 60 ||
    !background ||
    !foreground ||
    !cursor ||
    !selection ||
    ansi.some((c) => c === null)
  )
    return null;
  return {
    name,
    background,
    foreground,
    cursor,
    selection,
    ansi: ansi as string[],
  };
}

type SchemeSettings = Pick<Settings, 'terminalScheme' | 'customScheme'>;

/** The scheme the settings choose; the imported one if it is selected and saved. */
export function activeScheme(settings: SchemeSettings): CustomScheme {
  if (settings.terminalScheme === 'custom' && settings.customScheme)
    return settings.customScheme;
  return builtIn[settings.terminalScheme as BuiltInSchemeId] ?? builtIn.ink;
}

/** The xterm.js theme for a scheme. */
export function xtermTheme(s: CustomScheme): ITheme {
  const [black, red, green, yellow, blue, magenta, cyan, white] = s.ansi;
  const [
    brightBlack,
    brightRed,
    brightGreen,
    brightYellow,
    brightBlue,
    brightMagenta,
    brightCyan,
    brightWhite,
  ] = s.ansi.slice(8);
  return {
    background: s.background,
    foreground: s.foreground,
    cursor: s.cursor,
    cursorAccent: s.background,
    selectionBackground: s.selection,
    black,
    red,
    green,
    yellow,
    blue,
    magenta,
    cyan,
    white,
    brightBlack,
    brightRed,
    brightGreen,
    brightYellow,
    brightBlue,
    brightMagenta,
    brightCyan,
    brightWhite,
  };
}

type Rgb = [number, number, number];

const rgb = (colour: string): Rgb => [
  parseInt(colour.slice(1, 3), 16),
  parseInt(colour.slice(3, 5), 16),
  parseInt(colour.slice(5, 7), 16),
];

/** `from` moved `amount` (0 to 1) of the way towards `to`, as `#rrggbb`. */
function mix(from: string, to: string, amount: number): string {
  const a = rgb(from);
  const b = rgb(to);
  return `#${a
    .map((value, i) =>
      Math.round(value + (b[i] - value) * amount)
        .toString(16)
        .padStart(2, '0'),
    )
    .join('')}`;
}

function luminance(colour: string): number {
  const [r, g, b] = rgb(colour).map((value) => {
    const c = value / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG contrast ratio of two `#rrggbb` colours, 1 to 21. */
export function contrastRatio(a: string, b: string): number {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
}

/** Text must stay at least this readable on a highlight (WCAG AA). */
const READABLE = 4.5;

/**
 * What a scheme's text needs on a highlight: AA, or for a scheme whose own
 * text is softer than that (Solarized), 90% of what it has on its background.
 */
export const readableOn = (s: CustomScheme) =>
  Math.min(READABLE, contrastRatio(s.foreground, s.background) * 0.9);

/**
 * Search highlights for a scheme. The search addon cannot recolour the text
 * under a match, so the fill only tints the scheme's own background, far enough
 * to see but never so far that the foreground stops being readable; a border in
 * the accent colour carries the rest. The current match is tinted more strongly
 * than the others, as far as readable text allows.
 */
export function searchDecorations(s: CustomScheme) {
  const accent =
    contrastRatio(s.cursor, s.background) >= 3 ? s.cursor : s.foreground;
  let strength = 0.6;
  while (
    strength > 0.1 &&
    contrastRatio(s.foreground, mix(s.background, accent, strength)) <
      readableOn(s)
  )
    strength -= 0.05;
  return {
    matchBackground: mix(s.background, accent, strength / 2),
    matchBorder: mix(s.background, accent, 0.6),
    matchOverviewRuler: mix(s.background, accent, 0.6),
    activeMatchBackground: mix(s.background, accent, strength),
    activeMatchBorder: accent,
    activeMatchColorOverviewRuler: accent,
  };
}

const query = '(prefers-color-scheme: light)';
let stopWatching: (() => void) | null = null;

/** Sets the app theme on `<html>`; `system` follows Windows, live. */
export function applyTheme(theme: Settings['theme']) {
  stopWatching?.();
  stopWatching = null;
  const root = document.documentElement;
  const set = (light: boolean) => {
    root.dataset.theme = light ? 'light' : 'dark';
    document
      .querySelector('meta[name="theme-color"]')
      ?.setAttribute('content', light ? '#ebe6da' : '#0c0f15');
  };
  if (theme !== 'system') {
    set(theme === 'light');
    return;
  }
  const media = window.matchMedia(query);
  set(media.matches);
  const onChange = (event: MediaQueryListEvent) => set(event.matches);
  media.addEventListener('change', onChange);
  stopWatching = () => media.removeEventListener('change', onChange);
}
