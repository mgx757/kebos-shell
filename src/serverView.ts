import type { ServerOverview, ServerService } from './types';

export type ServiceFilter = 'all' | 'running' | 'failed';

/** How a service or container is doing, for its badge. */
export type Health = 'running' | 'failed' | 'busy' | 'stopped';

export function serviceHealth(service: ServerService): Health {
  if (service.active === 'failed') return 'failed';
  if (service.active === 'active')
    return service.sub === 'exited' ? 'stopped' : 'running';
  // activating, deactivating, reloading
  return service.active === 'inactive' ? 'stopped' : 'busy';
}

export function containerHealth(state: string): Health {
  if (state === 'running') return 'running';
  if (state === 'dead') return 'failed';
  return state === 'exited' || state === 'created' || state === 'paused'
    ? 'stopped'
    : 'busy';
}

/** `nginx` for `nginx.service`. */
export const shortUnit = (name: string) => name.replace(/\.service$/, '');

export function filterServices(
  services: ServerService[],
  filter: ServiceFilter,
  query: string,
) {
  const text = query.trim().toLowerCase();
  return services.filter(
    (s) =>
      (filter === 'all' || serviceHealth(s) === filter) &&
      (!text ||
        s.name.toLowerCase().includes(text) ||
        s.description.toLowerCase().includes(text)),
  );
}

/** Days, hours and minutes of an uptime. */
export function uptimeParts(seconds: number) {
  return {
    days: Math.floor(seconds / 86_400),
    hours: Math.floor((seconds % 86_400) / 3600),
    minutes: Math.floor((seconds % 3600) / 60),
  };
}

/** One reading of the live overview. */
export interface Point {
  at: number;
  cpu: number | null;
  memory: number | null;
  received: number | null;
  sent: number | null;
}
export type Measure = Exclude<keyof Point, 'at'>;

/** Ten minutes are kept, and shown once there are that many. */
export const HISTORY = 600_000;
const SHORTEST = 120_000;
/** Readings come every 3 seconds; a longer silence breaks the line. */
const GAP = 12_000;

export const memoryPercent = (o: ServerOverview) =>
  o.memoryTotal && o.memoryUsed !== null
    ? (o.memoryUsed / o.memoryTotal) * 100
    : null;

export function addPoint(points: Point[], o: ServerOverview, at: number) {
  const { cpu, received, sent } = o;
  return [
    ...points.filter((p) => p.at > at - HISTORY),
    { at, cpu, memory: memoryPercent(o), received, sent },
  ];
}

/** The time a chart covers: what there is, from 2 to 10 minutes. */
export function chartSpan(points: Point[]) {
  const end = points[points.length - 1]?.at ?? 0;
  const seen = end - (points[0]?.at ?? end);
  return {
    start: end - Math.min(HISTORY, Math.max(SHORTEST, seen)),
    end,
  };
}

/** An SVG path of one measure in a `width` × `height` box. */
export function chartPath(
  points: Point[],
  key: Measure,
  max: number,
  width: number,
  height: number,
) {
  const { start, end } = chartSpan(points);
  let last: number | null = null;
  return points
    .flatMap((p) => {
      const value = p[key];
      if (p.at < start) return [];
      if (value === null) {
        last = null;
        return [];
      }
      const jump = last === null || p.at - last > GAP ? 'M' : 'L';
      last = p.at;
      const x = ((p.at - start) / (end - start)) * width;
      const y = height - (Math.min(value, max) / max) * height;
      return `${jump}${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join('');
}

/** A round top for a chart of bytes a second. */
export function roundUp(value: number) {
  let top = 10 * 1024;
  while (top < value) top *= 2;
  return top;
}

/** What needs the owner's eye, worst first. */
export type Problem =
  | { kind: 'service' | 'container'; name: string }
  | { kind: 'disk'; name: string; percent: number }
  | { kind: 'memory'; percent: number }
  | { kind: 'load' }
  | { kind: 'reboot' };

const DISK_FULL = 90;
const MEMORY_FULL = 92;

export function problems(o: ServerOverview): Problem[] {
  const memory = memoryPercent(o);
  return [
    ...(o.failedServices ?? []).map((name) => ({
      kind: 'service' as const,
      name,
    })),
    ...(o.containers?.troubled ?? []).map((name) => ({
      kind: 'container' as const,
      name,
    })),
    ...o.disks
      .filter((d) => d.percent >= DISK_FULL)
      .map((d) => ({
        kind: 'disk' as const,
        name: d.mount,
        percent: Math.ceil(d.percent),
      })),
    ...(memory !== null && memory >= MEMORY_FULL
      ? [{ kind: 'memory' as const, percent: Math.round(memory) }]
      : []),
    // Over five minutes, more work waiting than twice the cores can take.
    ...(o.cores && o.load.length === 3 && o.load[1] > 2 * o.cores
      ? [{ kind: 'load' as const }]
      : []),
    ...(o.rebootNeeded ? [{ kind: 'reboot' as const }] : []),
  ];
}
