// The server page's filters and states: `npm run test:unit`.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  HISTORY,
  addPoint,
  chartPath,
  chartSpan,
  containerHealth,
  filterServices,
  problems,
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

const overview = (more = {}) => ({
  cpu: 10,
  memoryTotal: 100,
  memoryUsed: 50,
  received: 0,
  sent: 0,
  cores: 2,
  load: [1, 1, 1],
  disks: [{ mount: '/', percent: 40 }],
  failedServices: [],
  containers: { running: 1, total: 1, troubled: [] },
  rebootNeeded: false,
  ...more,
});

test('a healthy server has no problems, and unknown is not a problem', () => {
  assert.deepEqual(problems(overview()), []);
  assert.deepEqual(
    problems(
      overview({
        failedServices: null,
        containers: null,
        memoryUsed: null,
        load: [],
        cores: null,
      }),
    ),
    [],
  );
});

test('problems come with what they are about, services first', () => {
  const found = problems(
    overview({
      failedServices: ['a.service'],
      containers: { running: 1, total: 1, troubled: ['web'] },
      disks: [{ mount: '/', percent: 90.2 }],
      memoryUsed: 95,
      load: [1, 9, 1],
      rebootNeeded: true,
    }),
  );
  assert.deepEqual(
    found.map((p) => p.kind),
    ['service', 'container', 'disk', 'memory', 'load', 'reboot'],
  );
  assert.equal(found[2].percent, 91);
});

test('ten minutes of readings are kept', () => {
  let points = [];
  for (let at = 0; at <= 700_000; at += 3000)
    points = addPoint(points, overview(), at);
  const { start, end } = chartSpan(points);
  assert(end - start <= HISTORY && end - points[0].at < HISTORY);
});

test('a chart line breaks where readings are missing', () => {
  const at = (ms, cpu) => ({
    at: ms,
    cpu,
    memory: 1,
    received: null,
    sent: null,
  });
  const points = [at(0, null), at(60_000, 0), at(63_000, 50), at(120_000, 100)];
  assert.equal(
    chartPath(points, 'cpu', 100, 120, 10),
    'M60.0,10.0L63.0,5.0M120.0,0.0',
  );
  const hole = [at(0, 0), at(3000, null), at(6000, 0), at(120_000, 0)];
  assert.equal(
    chartPath(hole, 'cpu', 100, 120, 10),
    'M0.0,10.0M6.0,10.0M120.0,10.0',
  );
  assert.equal(chartPath(points, 'sent', 100, 120, 10), '');
  assert.equal(chartPath([], 'cpu', 100, 120, 10), '');
});
