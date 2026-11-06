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
  | 'io';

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

/** The bare text to show the user, never "Error: ..." or "[object Object]". */
export function errorMessage(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === 'string') return error;
  const converted = toAppError(error);
  if (converted instanceof AppError) return converted.message;
  return String(error);
}
