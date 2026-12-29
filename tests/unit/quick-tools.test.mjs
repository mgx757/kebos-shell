import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  formatJson,
  read,
  readJwt,
  readTime,
  suggestTool,
} from '../../src/quickTools.ts';

const b64 = (text) => Buffer.from(text).toString('base64');
const url = (value) => Buffer.from(JSON.stringify(value)).toString('base64url');
const token = (payload) => `${url({ alg: 'HS256' })}.${url(payload)}.c2ln`;

test('JSON is indented and its values stay as they were', () => {
  assert.equal(
    formatJson('{"a":[1,2,{}],"b":{"c":"x, {y}: \\"z\\""},"d":[]}'),
    '{\n  "a": [\n    1,\n    2,\n    {}\n  ],\n  "b": {\n    "c": "x, {y}: \\"z\\""\n  },\n  "d": []\n}',
  );
  assert.equal(
    formatJson('{"id":12345678901234567890,"n":1.0,"id":2}'),
    '{\n  "id": 12345678901234567890,\n  "n": 1.0,\n  "id": 2\n}',
  );
  assert.equal(formatJson(' 5 '), '5');
  assert.equal(formatJson('{a:1}'), null);
  assert.equal(formatJson(''), null);
});

test('indenting reads back as the same value', () => {
  const value = { 'k:1': [[], [[]], { a: null }], s: '\\"\n\u2028عربي', e: '' };
  assert.deepEqual(JSON.parse(formatJson(JSON.stringify(value))), value);
});

test('a line break from a wrapped selection is taken out', () => {
  assert.equal(formatJson('{"a":"one\r\ntwo"}'), '{\n  "a": "onetwo"\n}');
});

test('Base64 is read as text, and binary is only measured', () => {
  assert.deepEqual(read('base64', b64('مرحبا')), {
    kind: 'text',
    text: 'مرحبا',
  });
  assert.deepEqual(read('base64', 'aGk'), { kind: 'text', text: 'hi' });
  assert.deepEqual(read('base64', 'aGVs\n bG8='), {
    kind: 'text',
    text: 'hello',
  });
  assert.deepEqual(read('base64', b64('{"a":1}')).text, '{\n  "a": 1\n}');
  assert.deepEqual(
    read('base64', Buffer.from([0, 255, 3]).toString('base64')),
    {
      kind: 'problem',
      problem: 'binary',
      bytes: 3,
    },
  );
  assert.equal(read('base64', 'not base64!').problem, 'base64');
  assert.equal(read('base64', 'abcde').problem, 'base64');
});

test('a JWT shows its parts and times', () => {
  const jwt = readJwt(`Bearer ${token({ sub: 'سالم', exp: 1700000000 })}`);
  assert.match(jwt.header, /HS256/);
  assert.match(jwt.payload, /سالم/);
  assert.deepEqual(
    jwt.times.map((t) => [t.claim, t.date.toISOString()]),
    [['exp', '2023-11-14T22:13:20.000Z']],
  );
  assert.deepEqual(readJwt(token({ exp: 'soon', iat: 1e300 })).times, []);
  for (const text of ['a.b.c', 'www.example.com', token({}).slice(5), 'x'])
    assert.equal(readJwt(text), null, text);
});

test('Unix time is read by its length, and a date gives Unix time', () => {
  for (const text of [
    '1700000000',
    '1700000000000',
    '1700000000000000',
    '1700000000000000000',
    '2023-11-14T22:13:20Z',
    '2023-11-15 01:13:20+03:00',
  ])
    assert.equal(readTime(text).iso, '2023-11-14T22:13:20.000Z', text);
  assert.equal(readTime('0').iso, '1970-01-01T00:00:00.000Z');
  assert.equal(readTime('1700000000').milliseconds, '1700000000000');
  for (const text of [
    '',
    'today',
    '12:30',
    '2023-13-45',
    '99999999999999999999',
  ])
    assert.equal(readTime(text), null, text);
});

test('a tool is suggested only for a text that is plainly its own', () => {
  assert.equal(suggestTool(' {"a":1}\n'), 'json');
  assert.equal(suggestTool('[1,2]'), 'json');
  assert.equal(suggestTool(token({ a: 1 })), 'jwt');
  assert.equal(suggestTool('1700000000'), 'time');
  assert.equal(suggestTool(b64('hello world')), 'base64');
  for (const text of [
    '',
    '42',
    'true',
    'npm run test',
    'README.md',
    'NullPointerException',
    'src/components/App',
    'c8f9ef9a1b2c3d4e',
  ])
    assert.equal(suggestTool(text), null, text);
});
