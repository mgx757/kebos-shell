import { useEffect, useRef, useState } from 'react';
import { watchServer } from './api';
import { AppError, toAppError } from './errors';
import type { ErrorCode } from './errors';
import type { ServerEvent, ServerLive } from './types';

/** Tries again by itself this often, this long after the last end. */
const RETRIES = 3;
const RETRY_AFTER = 5000;
/** Ends another try can mend; a missing key or a finished log can't. */
const PASSING: readonly string[] = ['server_unreachable', 'server_timeout'];

/**
 * Keeps `live` reading while the window is visible. `null` reads nothing.
 * Returns whether the connection gives data, and why it ended if it did.
 */
export function useServerWatch(
  hostId: string,
  live: ServerLive | null,
  onEvent: (event: Exclude<ServerEvent, { event: 'ended' }>) => void,
  onStart: () => void,
  /** Another number starts it again. */
  again: number,
) {
  const [flowing, setFlowing] = useState(false);
  const [ended, setEnded] = useState<AppError | null>(null);
  const handlers = useRef({ onEvent, onStart });
  handlers.current = { onEvent, onStart };
  const wanted = live ? JSON.stringify(live) : null;

  useEffect(() => {
    setFlowing(false);
    setEnded(null);
    if (!wanted) return;
    let alive = true;
    let stop: (() => void) | null = null;
    let failures = 0;
    let timer: number | undefined;
    /** Which start an answer belongs to. */
    let turn = 0;

    const finish = (error: AppError) => {
      close();
      setFlowing(false);
      setEnded(error);
      if (PASSING.includes(error.code) && failures < RETRIES) {
        failures += 1;
        timer = window.setTimeout(() => void start(), RETRY_AFTER);
      }
    };
    function close() {
      turn += 1;
      window.clearTimeout(timer);
      stop?.();
      stop = null;
    }
    async function start() {
      close();
      if (!alive || document.hidden) return;
      const mine = turn;
      handlers.current.onStart();
      try {
        const end = await watchServer(
          hostId,
          JSON.parse(wanted ?? 'null') as ServerLive,
          (event) => {
            if (mine !== turn) return;
            if (event.event === 'ended') {
              finish(new AppError(event.code as ErrorCode, event.message));
              return;
            }
            failures = 0;
            setFlowing(true);
            setEnded(null);
            handlers.current.onEvent(event);
          },
          () => mine === turn,
        );
        if (mine === turn) stop = end;
        else end();
      } catch (e) {
        if (mine !== turn) return;
        const error = toAppError(e);
        finish(
          error instanceof AppError ? error : new AppError('io', String(e)),
        );
      }
    }
    const onVisible = () => {
      if (document.hidden) {
        close();
        setFlowing(false);
      } else void start();
    };
    void start();
    document.addEventListener('visibilitychange', onVisible);
    return () => {
      alive = false;
      document.removeEventListener('visibilitychange', onVisible);
      close();
    };
  }, [hostId, wanted, again]);

  return { flowing, ended };
}
