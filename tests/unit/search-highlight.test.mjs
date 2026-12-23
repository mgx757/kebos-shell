import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  builtIn,
  contrastRatio,
  readableOn,
  searchDecorations,
} from '../../src/theme.ts';

for (const [id, scheme] of Object.entries(builtIn)) {
  test(`search highlights are readable and visible in ${id}`, () => {
    const d = searchDecorations(scheme);
    for (const fill of [d.matchBackground, d.activeMatchBackground])
      assert(
        contrastRatio(scheme.foreground, fill) >= readableOn(scheme),
        `text on ${fill} in ${id}`,
      );
    // Where text is soft (Solarized) the fill stays close to the background, so
    // the border is what makes the current match stand out.
    assert(contrastRatio(d.activeMatchBorder, scheme.background) >= 3);
    assert.notEqual(d.matchBackground, d.activeMatchBackground);
  });
}
