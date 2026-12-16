import test from 'node:test';
import assert from 'node:assert/strict';
import { parseQr } from '../../src/phoneQr.ts';

const good =
  '<?xml version="1.0" standalone="yes"?><svg xmlns="http://www.w3.org/2000/svg" version="1.1" width="261" height="261" viewBox="0 0 261 261" shape-rendering="crispEdges"><rect x="0" y="0" width="261" height="261" fill="#fff"/><path fill="#000" d="M36 36h9v9H36V36M45 36h9v9H45V36"/></svg>';

test('the QR code is read from the app SVG', () => {
  assert.deepEqual(parseQr(good), {
    size: 261,
    path: 'M36 36h9v9H36V36M45 36h9v9H45V36',
  });
});

test('markup that is not the expected shape is refused', () => {
  assert.equal(parseQr(''), null);
  assert.equal(
    parseQr(good.replace('viewBox="0 0 261 261"', 'viewBox="0 0 261 200"')),
    null,
  );
  assert.equal(parseQr(good.replace('M36 36h9', '"><script>x</script>')), null);
  assert.equal(parseQr(good.replace(' d="', ' x="')), null);
});
