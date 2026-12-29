import type { ServerService } from './types';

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
