// The server page's filters and states: `npm run test:unit`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  containerHealth,
  filterServices,
  serviceHealth,
  shortUnit,
  uptimeParts,
} from '../../src/serverView.ts';

const service = (name, active, sub, description = '') => ({
  name,
  active,
  sub,
  description,
  guarded: false,
});
const all = [
  service('app.service', 'failed', 'failed', 'My shop'),
  service('nginx.service', 'active', 'running', 'Web server'),
  service('ufw.service', 'active', 'exited', 'Firewall'),
  service('old.service', 'inactive', 'dead'),
  service('slow.service', 'activating', 'start'),
];

test('each state gets one badge', () => {
  assert.deepEqual(all.map(serviceHealth), [
    'failed',
    'running',
    'stopped',
    'stopped',
    'busy',
  ]);
  assert.deepEqual(
    ['running', 'exited', 'dead', 'restarting'].map(containerHealth),
    ['running', 'stopped', 'failed', 'busy'],
  );
});

test('services are filtered by state and by name or description', () => {
  const names = (filter, query) =>
    filterServices(all, filter, query).map((s) => shortUnit(s.name));
  assert.equal(names('all', '').length, 5);
  assert.deepEqual(names('failed', ''), ['app']);
  assert.deepEqual(names('running', ' WEB '), ['nginx']);
  assert.deepEqual(names('running', 'shop'), []);
});

test('an uptime is split into days, hours and minutes', () => {
  assert.deepEqual(uptimeParts(93_784), { days: 1, hours: 2, minutes: 3 });
});
