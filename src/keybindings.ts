// App shortcuts. Only the keys the user changed are stored (settings.keybindings);
// everything else reads the defaults below. Pure functions, so they can be tested.

export type ActionId =
  | 'newSession'
  | 'closeSession'
  | 'palette'
  | 'searchAll'
  | 'moveTabBack'
  | 'moveTabForward'
  | 'copy'
  | 'paste'
  | 'zoomIn'
  | 'zoomOut'
  | 'zoomReset'
  | 'previousPrompt'
  | 'nextPrompt'
  | 'selectPreviousBlock';

export interface ActionDef {
  id: ActionId;
  /** i18n key of the action's name. */
  label: string;
  /** Canonical keys, e.g. `Ctrl+Shift+T`. */
  keys: string;
}

export const ACTIONS: readonly ActionDef[] = [
  {
    id: 'newSession',
    label: 'shortcuts.actions.newSession',
    keys: 'Ctrl+Shift+T',
  },
  {
    id: 'closeSession',
    label: 'shortcuts.actions.closeSession',
    keys: 'Ctrl+Shift+W',
  },
  { id: 'palette', label: 'shortcuts.actions.palette', keys: 'Ctrl+Shift+P' },
  {
    id: 'searchAll',
    label: 'shortcuts.actions.searchAll',
    keys: 'Ctrl+Shift+F',
  },
  {
    id: 'moveTabBack',
    label: 'shortcuts.actions.moveTabBack',
    keys: 'Ctrl+Shift+PageUp',
  },
  {
    id: 'moveTabForward',
    label: 'shortcuts.actions.moveTabForward',
    keys: 'Ctrl+Shift+PageDown',
  },
  { id: 'copy', label: 'shortcuts.actions.copy', keys: 'Ctrl+Shift+C' },
  { id: 'paste', label: 'shortcuts.actions.paste', keys: 'Ctrl+Shift+V' },
  { id: 'zoomIn', label: 'shortcuts.actions.zoomIn', keys: 'Ctrl+Equal' },
  { id: 'zoomOut', label: 'shortcuts.actions.zoomOut', keys: 'Ctrl+Minus' },
  { id: 'zoomReset', label: 'shortcuts.actions.zoomReset', keys: 'Ctrl+0' },
  {
    id: 'previousPrompt',
    label: 'shortcuts.actions.previousPrompt',
    keys: 'Ctrl+ArrowUp',
  },
  {
    id: 'nextPrompt',
    label: 'shortcuts.actions.nextPrompt',
    keys: 'Ctrl+ArrowDown',
  },
  {
    id: 'selectPreviousBlock',
    label: 'shortcuts.actions.selectPreviousBlock',
    keys: 'Ctrl+Shift+ArrowUp',
  },
];

/** Block keys: they go to the program in the terminal when command blocks are
 * off, or a full-screen program is showing. */
export const BLOCK_ACTIONS: readonly ActionId[] = [
  'previousPrompt',
  'nextPrompt',
  'selectPreviousBlock',
];

export type Overrides = Readonly<Record<string, string>>;

const IDS = new Set<string>(ACTIONS.map((a) => a.id));

/** The keys an action uses now. Unknown ids in a saved file are ignored. */
export function keysFor(id: ActionId, overrides: Overrides = {}): string {
  const changed = overrides[id];
  if (changed && IDS.has(id)) return changed;
  return ACTIONS.find((a) => a.id === id)?.keys ?? '';
}

/** The action that uses these keys, if any. */
export function actionFor(
  keys: string,
  overrides: Overrides = {},
): ActionId | undefined {
  return ACTIONS.find((a) => keysFor(a.id, overrides) === keys)?.id;
}

/** `Numpad0`, `NumpadAdd` and `NumpadSubtract` count as `0`, `Equal`, `Minus`. */
function keyToken(code: string): string | null {
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit\d$/.test(code)) return code.slice(5);
  if (/^Numpad\d$/.test(code)) return code.slice(6);
  if (code === 'NumpadAdd') return 'Equal';
  if (code === 'NumpadSubtract') return 'Minus';
  if (
    /^(F\d{1,2}|Arrow(Up|Down|Left|Right)|Page(Up|Down)|Home|End|Insert|Delete|Enter|Tab|Space|Backspace|Equal|Minus|Comma|Period|Slash|Backslash|Semicolon|Quote|Backquote|BracketLeft|BracketRight)$/.test(
      code,
    )
  )
    return code;
  return null;
}

interface KeyLike {
  code: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
}

/** The canonical keys of a key press, or null for a bare modifier or a key
 * that can't be bound. Modifier order is always Ctrl, Alt, Shift. */
export function eventKeys(event: KeyLike): string | null {
  if (event.metaKey) return null;
  const key = keyToken(event.code);
  if (!key) return null;
  return [
    event.ctrlKey ? 'Ctrl' : '',
    event.altKey ? 'Alt' : '',
    event.shiftKey ? 'Shift' : '',
    key,
  ]
    .filter(Boolean)
    .join('+');
}

/** Whether a key press is this action's shortcut. */
export function matchesAction(
  event: KeyLike,
  id: ActionId,
  overrides: Overrides = {},
): boolean {
  const keys = eventKeys(event);
  return keys !== null && keys === keysFor(id, overrides);
}

/** Whether a key press belongs to any app action (the terminal must not see it). */
export function isAppShortcut(event: KeyLike, overrides: Overrides = {}) {
  const keys = eventKeys(event);
  return keys !== null && actionFor(keys, overrides) !== undefined;
}

const SYMBOLS: Record<string, string> = { Equal: '=', Minus: '-' };

/** Keys as shown to people: `Ctrl+Equal` reads `Ctrl+=`. */
export function displayKeys(keys: string): string {
  return keys
    .split('+')
    .map((part) => SYMBOLS[part] ?? part)
    .join('+');
}

/** Keys in the look the keyboard hints already use: `Ctrl Shift T`. */
export function hintKeys(keys: string): string {
  return displayKeys(keys).split('+').join(' ');
}

const TERMINAL_LETTERS = new Set(['C', 'D', 'Z', 'R', 'L']);

/** Keys a shell or a terminal program needs: Ctrl+C, D, Z, R, L and the arrows. */
export function terminalNeeds(keys: string): boolean {
  const parts = keys.split('+');
  const key = parts[parts.length - 1] ?? '';
  const mods = parts.slice(0, -1);
  if (key.startsWith('Arrow')) return true;
  return mods.length === 1 && mods[0] === 'Ctrl' && TERMINAL_LETTERS.has(key);
}

export type Check =
  | { kind: 'ok' }
  | { kind: 'invalid' }
  | { kind: 'conflict'; with: ActionId }
  | { kind: 'terminal' };

/** Checks keys that are about to be given to an action. A conflict blocks; the
 * terminal warning can be accepted. */
export function checkBinding(
  id: ActionId,
  keys: string,
  overrides: Overrides = {},
): Check {
  const parts = keys.split('+');
  const key = parts[parts.length - 1] ?? '';
  // Typing must stay possible: a plain letter, or Shift alone, can't be bound.
  const guarded = parts.includes('Ctrl') || parts.includes('Alt');
  if (!guarded && !/^F\d{1,2}$/.test(key)) return { kind: 'invalid' };
  const other = ACTIONS.find(
    (a) => a.id !== id && keysFor(a.id, overrides) === keys,
  );
  if (other) return { kind: 'conflict', with: other.id };
  if (terminalNeeds(keys)) return { kind: 'terminal' };
  return { kind: 'ok' };
}

/** The overrides after giving an action keys; a default is not stored. */
export function withBinding(
  overrides: Overrides,
  id: ActionId,
  keys: string,
): Record<string, string> {
  const next: Record<string, string> = { ...overrides };
  const fallback = ACTIONS.find((a) => a.id === id)?.keys;
  if (keys === fallback) delete next[id];
  else next[id] = keys;
  return next;
}
