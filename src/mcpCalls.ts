// The recent agent calls list: filters and CSV export. Pure, tested alone.
import type { McpCall } from './types';

export type CallFilter = 'all' | 'refused' | 'granted' | 'actions';

/** Tools that change something (keep in step with ACTIONS in tools.rs). */
export const ACTION_TOOLS = [
  'run_command',
  'start_project',
  'stop_project',
  'free_port',
  'create_checkpoint',
];

export function filterCalls(calls: McpCall[], filter: CallFilter): McpCall[] {
  switch (filter) {
    case 'refused':
      return calls.filter((c) => !c.allowed);
    case 'granted':
      return calls.filter((c) => c.granted);
    case 'actions':
      return calls.filter((c) => ACTION_TOOLS.includes(c.tool));
    default:
      return calls;
  }
}

/** A CSV cell: quoted when it has a comma, quote or line break; a leading
 * =, +, - or @ is kept as text so a spreadsheet doesn't run it. */
function cell(value: string): string {
  const safe = /^[=+\-@]/.test(value) ? `'${value}` : value;
  return /[",\r\n]/.test(safe) ? `"${safe.replace(/"/g, '""')}"` : safe;
}

export function callsCsv(calls: McpCall[]): string {
  const rows = calls.map((c) =>
    [
      new Date(c.at).toISOString(),
      c.tool,
      c.session ?? '',
      c.allowed ? 'allowed' : 'refused',
      c.granted ? 'yes' : 'no',
    ]
      .map(cell)
      .join(','),
  );
  return ['time,tool,session,result,without_asking', ...rows].join('\r\n');
}
