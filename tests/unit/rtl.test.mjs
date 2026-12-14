import test from 'node:test';
import assert from 'node:assert/strict';
import { findRtlRuns, hasRtl, paletteColour } from '../../src/rtl.ts';

const cells = (text) => Array.from(text);
const runs = (text) =>
  findRtlRuns(cells(text)).map((r) =>
    Array.from(text).slice(r.start, r.end).join(''),
  );

test('a line without right-to-left letters has no runs', () => {
  assert.equal(hasRtl('PS C:\\Users\\nawaf> dir'), false);
  assert.deepEqual(runs('PS C:\\Users\\nawaf> dir'), []);
});

test('an Arabic sentence is one run, with its spaces', () => {
  assert.deepEqual(runs('مرحبا بالعالم'), ['مرحبا بالعالم']);
  assert.deepEqual(runs('PS C:\\> echo مرحبا بك'), ['مرحبا بك']);
});

test('Latin words and digits inside an Arabic sentence stay in its run', () => {
  assert.deepEqual(runs('افتح ملف config.json الآن'), [
    'افتح ملف config.json الآن',
  ]);
  assert.deepEqual(runs('عدد 15 ملف'), ['عدد 15 ملف']);
});

test('punctuation right after a run joins it', () => {
  assert.deepEqual(runs('تم الحفظ.'), ['تم الحفظ.']);
  assert.deepEqual(runs('هل أنت متأكد؟ yes'), ['هل أنت متأكد؟']);
});

test('quotes and brackets around a run are taken in as a pair', () => {
  assert.deepEqual(runs('echo "مرحبا بالعالم"'), ['"مرحبا بالعالم"']);
  assert.deepEqual(runs('(ملاحظة)'), ['(ملاحظة)']);
  assert.deepEqual(runs('«نص»'), ['«نص»']);
  // An unmatched quote stays outside.
  assert.deepEqual(runs('say "مرحبا'), ['مرحبا']);
});

test('a run after other text is drawn from its left edge', () => {
  const at = (text) => findRtlRuns(cells(text)).map((r) => r.after);
  assert.deepEqual(at('مرحبا'), [false]);
  assert.deepEqual(at('   مرحبا'), [false]);
  assert.deepEqual(at('echo مرحبا'), [true]);
  assert.deepEqual(at('│ اسم │ مدينة │'), [true, true]);
});

test('table columns and frames split runs', () => {
  assert.deepEqual(runs('│ اسم │ مدينة │'), ['اسم', 'مدينة']);
  assert.deepEqual(runs('ملف  حجم'), ['ملف', 'حجم']);
  assert.deepEqual(runs('a|ب|c'), ['ب']);
});

test('harakat stay in their cell and the second half of a wide cell is empty', () => {
  const row = ['ب', 'ِ', 'س', '', 'م'];
  assert.deepEqual(findRtlRuns(row), [{ start: 0, end: 5, after: false }]);
});

test('Hebrew is right-to-left too', () => {
  assert.deepEqual(runs('git commit -m שלום עולם'), ['שלום עולם']);
});

test('the 256-colour palette', () => {
  const theme = { red: '#ff0000' };
  assert.equal(paletteColour(1, theme), '#ff0000');
  assert.equal(paletteColour(16, theme), 'rgb(0,0,0)');
  assert.equal(paletteColour(196, theme), 'rgb(255,0,0)');
  assert.equal(paletteColour(232, theme), 'rgb(8,8,8)');
  assert.equal(paletteColour(255, theme), 'rgb(238,238,238)');
});
