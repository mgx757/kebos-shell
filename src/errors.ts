/** Error codes sent by the back end (`src-tauri/src/error.rs`). */
export type ErrorCode =
  | 'not_found'
  | 'already_running'
  | 'must_stop_first'
  | 'limit_reached'
  | 'invalid_input'
  | 'permission_unavailable'
  | 'uac_declined'
  | 'storage'
  | 'shutting_down'
  | 'busy'
  | 'shell_unavailable'
  | 'io'
  | 'ssh_not_installed'
  | 'pinned_sessions_running'
  | 'update_while_elevated'
  | 'unsupported_platform'
  | 'agent_limit'
  | 'review_outdated'
  | 'merge_blocked'
  | 'git_identity'
  | 'git_too_old'
  | 'no_repository'
  | 'no_commit'
  | 'no_branch'
  | 'ssh_host_key'
  | 'ssh_key_needed'
  | 'server_unreachable'
  | 'server_timeout'
  | 'server_unsupported';

/** A rejected command, carrying the back end's error code. */
export class AppError extends Error {
  readonly code: ErrorCode;

  constructor(code: ErrorCode, message: string) {
    super(message);
    this.name = 'AppError';
    this.code = code;
  }
}

/** Turns what a command rejected with into an `AppError` when it has a code. */
export function toAppError(error: unknown): unknown {
  if (
    typeof error === 'object' &&
    error !== null &&
    typeof (error as { code?: unknown }).code === 'string' &&
    typeof (error as { message?: unknown }).message === 'string'
  ) {
    const { code, message } = error as { code: ErrorCode; message: string };
    return new AppError(code, message);
  }
  return error;
}

/** Every code the back end sends, for checking a code that came over IPC. */
export const ERROR_CODES: readonly ErrorCode[] = [
  'not_found',
  'already_running',
  'must_stop_first',
  'limit_reached',
  'invalid_input',
  'permission_unavailable',
  'uac_declined',
  'storage',
  'shutting_down',
  'busy',
  'shell_unavailable',
  'ssh_not_installed',
  'pinned_sessions_running',
  'update_while_elevated',
  'unsupported_platform',
  'ssh_host_key',
  'ssh_key_needed',
  'server_unreachable',
  'server_timeout',
  'server_unsupported',
  'io',
];

/**
 * The bare text to show the user, never "Error: ..." or "[object Object]".
 * `localize` gives the text for an error code in the interface language, or
 * nothing to keep the back end's English message.
 */
export function errorMessage(
  error: unknown,
  localize?: (code: ErrorCode) => string | undefined,
): string {
  const converted = toAppError(error);
  if (converted instanceof AppError) {
    const known = ERROR_CODES.includes(converted.code);
    return (
      (known ? localize?.(converted.code) : undefined) ?? converted.message
    );
  }
  if (error instanceof Error) return error.message;
  if (typeof error === 'string') return error;
  return String(error);
}
