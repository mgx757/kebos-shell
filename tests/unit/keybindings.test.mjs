import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  ACTIONS,
  actionFor,
  checkBinding,
  displayKeys,
  eventKeys,
  hintKeys,
  isAppShortcut,
  keysFor,
  matchesAction,
  terminalNeeds,
  withBinding,
} from '../../src/keybindings.ts';

const press = (code, mods = {}) => ({
  code,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  metaKey: false,
  ...mods,
});
const ctrlShift = { ctrlKey: true, shiftKey: true };

test('defaults are unique and match their key presses', () => {
  assert.equal(new Set(ACTIONS.map((a) => a.keys)).size, ACTIONS.length);
  assert(matchesAction(press('KeyT', ctrlShift), 'newSession'));
  assert(matchesAction(press('NumpadAdd', { ctrlKey: true }), 'zoomIn'));
  assert(matchesAction(press('Numpad0', { ctrlKey: true }), 'zoomReset'));
  assert(!matchesAction(press('KeyT', { ctrlKey: true }), 'newSession'));
});

test('a changed binding replaces the default and frees the old keys', () => {
  const overrides = { searchAll: 'Ctrl+Alt+K' };
  const alt = { ctrlKey: true, altKey: true };
  assert.equal(keysFor('searchAll', overrides), 'Ctrl+Alt+K');
  assert(matchesAction(press('KeyK', alt), 'searchAll', overrides));
  assert(!matchesAction(press('KeyF', ctrlShift), 'searchAll', overrides));
  assert.equal(actionFor('Ctrl+Shift+F', overrides), undefined);
  assert(!isAppShortcut(press('KeyF', ctrlShift), overrides));
  assert.equal(keysFor('nope', { nope: 'Ctrl+K' }), '');
});

test('bare modifiers, the Windows key and odd keys are not bindings', () => {
  assert.equal(eventKeys(press('ControlLeft', { ctrlKey: true })), null);
  assert.equal(
    eventKeys(press('KeyK', { ctrlKey: true, metaKey: true })),
    null,
  );
  assert.equal(eventKeys(press('Escape')), null);
  assert.equal(
    eventKeys(press('KeyK', { shiftKey: true, ctrlKey: true, altKey: true })),
    'Ctrl+Alt+Shift+K',
  );
});

test('conflicts block, terminal keys warn, plain keys are invalid', () => {
  assert.deepEqual(checkBinding('copy', 'Ctrl+Shift+T'), {
    kind: 'conflict',
    with: 'newSession',
  });
  assert.deepEqual(checkBinding('copy', 'Ctrl+Shift+C'), { kind: 'ok' });
  for (const keys of [
    'Ctrl+C',
    'Ctrl+D',
    'Ctrl+Z',
    'Ctrl+R',
    'Ctrl+L',
    'Ctrl+ArrowLeft',
    'Alt+ArrowLeft',
  ])
    assert.deepEqual(checkBinding('copy', keys), { kind: 'terminal' }, keys);
  assert.deepEqual(checkBinding('copy', 'T'), { kind: 'invalid' });
  assert.deepEqual(checkBinding('copy', 'Shift+T'), { kind: 'invalid' });
  assert.deepEqual(checkBinding('copy', 'F5'), { kind: 'ok' });
  assert.deepEqual(
    checkBinding('copy', 'Ctrl+Alt+K', { paste: 'Ctrl+Alt+K' }),
    {
      kind: 'conflict',
      with: 'paste',
    },
  );
  assert.deepEqual(
    checkBinding('copy', 'Ctrl+Shift+F', { searchAll: 'Ctrl+Alt+K' }),
    { kind: 'ok' },
  );
  assert(terminalNeeds('Ctrl+C') && !terminalNeeds('Ctrl+Shift+C'));
});

test('only changed bindings are stored', () => {
  let o = withBinding({}, 'searchAll', 'Ctrl+Alt+K');
  assert.deepEqual(o, { searchAll: 'Ctrl+Alt+K' });
  o = withBinding(o, 'searchAll', 'Ctrl+Shift+F');
  assert.deepEqual(o, {});
});

test('keys read as people expect', () => {
  assert.equal(displayKeys('Ctrl+Equal'), 'Ctrl+=');
  assert.equal(hintKeys('Ctrl+Shift+T'), 'Ctrl Shift T');
});
