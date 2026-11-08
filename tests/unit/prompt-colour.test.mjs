// The coloured prompt draws the folder in ANSI bright yellow, so every built-in
// terminal scheme needs a bright yellow that is readable on its background.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { builtIn, contrastRatio } from '../../src/theme.ts';

test('bright yellow is readable on every built-in scheme', () => {
  for (const [id, scheme] of Object.entries(builtIn)) {
    const ratio = contrastRatio(scheme.ansi[11], scheme.background);
    assert.ok(ratio >= 4.5, `${id}: ${ratio.toFixed(2)}`);
  }
});
