// Matching for "Search all sessions". Pure, so the unit tests can run it.

export const MAX_RESULTS = 500;

export type Matcher =
  | { ok: true; find: (line: string) => [number, number] | null }
  | { ok: false; error: string };

/** A case-insensitive matcher: the query is text, or a regular expression. */
export function compileMatcher(query: string, regex: boolean): Matcher {
  if (!query) return { ok: false, error: '' };
  if (!regex) {
    const needle = query.toLowerCase();
    return {
      ok: true,
      find: (line) => {
        const at = line.toLowerCase().indexOf(needle);
        return at < 0 ? null : [at, at + needle.length];
      },
    };
  }
  try {
    const pattern = new RegExp(query, 'i');
    return {
      ok: true,
      find: (line) => {
        const found = pattern.exec(line);
        // An empty match (`a*`) would match every line and highlight nothing.
        return found && found[0].length > 0
          ? [found.index, found.index + found[0].length]
          : null;
      },
    };
  } catch (error) {
    return {
      ok: false,
      error: error instanceof Error ? error.message : String(error),
    };
  }
}

export interface Hit {
  sessionId: string;
  row: number;
  text: string;
  start: number;
  end: number;
}

/** Keeps a long line readable: the match with some text on each side. */
export function snippet(
  text: string,
  start: number,
  end: number,
  before = 40,
  after = 120,
) {
  const from = Math.max(0, start - before);
  const to = Math.min(text.length, end + after);
  return {
    head: (from > 0 ? '…' : '') + text.slice(from, start),
    match: text.slice(start, end),
    tail: text.slice(end, to) + (to < text.length ? '…' : ''),
  };
}

export interface Source {
  id: string;
  count: number;
  line: (row: number) => string;
}

/** Searches the sources in steps: `schedule` runs the next step between
 * animation frames. Stops at MAX_RESULTS. Returns a cancel function. */
export function runSearch(
  sources: Source[],
  matcher: Extract<Matcher, { ok: true }>,
  onHits: (hits: Hit[], done: boolean) => void,
  schedule: (work: () => void) => void,
  budgetMs = 8,
  now: () => number = () => performance.now(),
): () => void {
  let cancelled = false;
  let source = 0;
  let row = 0;
  const hits: Hit[] = [];
  const tick = () => {
    if (cancelled) return;
    const started = now();
    while (source < sources.length) {
      const current = sources[source];
      if (!current) break;
      while (row < current.count) {
        const text = current.line(row);
        const found = text ? matcher.find(text) : null;
        if (found)
          hits.push({
            sessionId: current.id,
            row,
            text,
            start: found[0],
            end: found[1],
          });
        row++;
        if (hits.length >= MAX_RESULTS) {
          onHits([...hits], true);
          return;
        }
        if (row % 256 === 0 && now() - started > budgetMs) {
          onHits([...hits], false);
          schedule(tick);
          return;
        }
      }
      source++;
      row = 0;
    }
    onHits([...hits], true);
  };
  schedule(tick);
  return () => {
    cancelled = true;
  };
}
