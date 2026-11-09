/**
 * Watches one terminal's xterm write queue. In xterm 6.0.0, if parsing a
 * written chunk throws, the queue stops for good: later write callbacks never
 * run, the page never acknowledges, and the engine holds the shell at its high
 * watermark (docs/bench/README.md, "1.4: flood stalls").
 *
 * When writes are waiting and no callback has run for `stallMs` of visible
 * time, the watchdog acknowledges everything queued, reports the stall once,
 * and from then on acknowledges each new frame as it arrives, so the shell is
 * never held. The caller stops writing into the dead terminal and offers a
 * reset, which attaches a new one that starts from the session's history.
 */

/** No write callback for this long, with writes waiting, is a stall. */
export const STALL_MS = 5000;
const CHECK_EVERY_MS = 1000;

export interface WatchdogOptions {
  /** Tells the engine every frame up to `seq` has been handled. */
  ack: (seq: number) => void;
  /** Called once, when the stall is found. */
  onStall: () => void;
  /** Hidden pages throttle timers, so only visible time counts. */
  visible: () => boolean;
  now?: () => number;
  /** Runs `check` every `ms`; returns a function that stops it. */
  every?: (check: () => void, ms: number) => () => void;
  stallMs?: number;
}

export interface WriteWatchdog {
  /**
   * A frame is about to be written. Returns false after a stall: the frame has
   * been acknowledged here and must not be written.
   */
  queued: (seq: number) => boolean;
  /** xterm ran the write callback of frame `seq`. */
  written: (seq: number) => void;
  /** Looks for a stall now; the timer calls it too. */
  check: () => void;
  readonly stalled: boolean;
  dispose: () => void;
}

const interval = (check: () => void, ms: number) => {
  const timer = setInterval(check, ms);
  return () => clearInterval(timer);
};

export function createWriteWatchdog(options: WatchdogOptions): WriteWatchdog {
  const now = options.now ?? Date.now;
  const stallMs = options.stallMs ?? STALL_MS;
  let queuedSeq = 0,
    writtenSeq = 0,
    since = 0,
    stalled = false;
  const waiting = () => queuedSeq > writtenSeq;
  const check = () => {
    if (stalled || !waiting()) return;
    const at = now();
    if (!options.visible()) {
      since = at;
      return;
    }
    if (at - since < stallMs) return;
    stalled = true;
    options.ack(queuedSeq);
    options.onStall();
  };
  const stop = (options.every ?? interval)(check, CHECK_EVERY_MS);
  return {
    queued(seq) {
      if (stalled) {
        options.ack(seq);
        return false;
      }
      if (!waiting()) since = now();
      queuedSeq = Math.max(queuedSeq, seq);
      return true;
    },
    written(seq) {
      writtenSeq = Math.max(writtenSeq, seq);
      since = now();
    },
    check,
    get stalled() {
      return stalled;
    },
    dispose: stop,
  };
}

let lastError: string | null = null;

/** The last uncaught error or rejection on the page, if any, kept short. */
export const lastPageError = () => lastError;

if (typeof window !== 'undefined') {
  const keep = (value: unknown) => {
    const text =
      value instanceof Error
        ? `${value.name}: ${value.message}`
        : String(value ?? 'unknown');
    lastError = text.slice(0, 300);
  };
  window.addEventListener('error', (event) =>
    keep(event.error ?? event.message),
  );
  window.addEventListener('unhandledrejection', (event) => keep(event.reason));
}
