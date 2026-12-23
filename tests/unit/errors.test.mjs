// Frontend unit tests: `npm run test:unit`. Node runs the TypeScript module directly.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { AppError, errorMessage, toAppError } from '../../src/errors.ts';

test('errorMessage returns the bare message of an AppError', () => {
  const error = new AppError(
    'must_stop_first',
    'Stop the project before removing it.',
  );
  assert.equal(errorMessage(error), 'Stop the project before removing it.');
  assert.equal(error.code, 'must_stop_first');
  assert(error instanceof Error);
});

test('errorMessage returns the bare message of a plain Error', () => {
  const error = new Error('Open the Windows desktop app to use this feature.');
  assert.equal(String(error).startsWith('Error: '), true);
  assert.equal(
    errorMessage(error),
    'Open the Windows desktop app to use this feature.',
  );
});

test('errorMessage returns a string unchanged', () => {
  assert.equal(
    errorMessage('Session no longer exists.'),
    'Session no longer exists.',
  );
});

test('a rejected { code, message } becomes an AppError', () => {
  const rejected = {
    code: 'permission_unavailable',
    message: 'Restricted sessions are unavailable.',
  };
  const converted = toAppError(rejected);
  assert(converted instanceof AppError);
  assert.equal(converted.code, 'permission_unavailable');
  assert.equal(errorMessage(converted), 'Restricted sessions are unavailable.');
  // Even unconverted, the raw object never shows as [object Object].
  assert.equal(errorMessage(rejected), 'Restricted sessions are unavailable.');
});

test('values that are not errors are left alone', () => {
  assert.equal(toAppError('text'), 'text');
  assert.equal(toAppError(null), null);
  assert.equal(errorMessage(42), '42');
});

test('a known code shows its localized text; the English message is the fallback', () => {
  const error = new AppError('must_stop_first', 'Stop the project first.');
  const localize = (code) => `localized ${code}`;
  assert.equal(errorMessage(error, localize), 'localized must_stop_first');
  // No text for the code: the back end's message.
  assert.equal(
    errorMessage(error, () => undefined),
    'Stop the project first.',
  );
  // A code this frontend doesn't know keeps the back end's message.
  const unknown = { code: 'from_the_future', message: 'Something new.' };
  assert.equal(errorMessage(unknown, localize), 'Something new.');
  // Plain errors are never localized by code.
  assert.equal(errorMessage(new Error('Plain.'), localize), 'Plain.');
});
