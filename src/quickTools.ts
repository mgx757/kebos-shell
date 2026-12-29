// Quick text tools: what a selected text can be read as. Everything happens
// here, in the window: no text leaves it. Pure functions, so they can be tested.

export const TOOLS = ['json', 'jwt', 'base64', 'time'] as const;
export type Tool = (typeof TOOLS)[number];

export type Problem = 'empty' | 'json' | 'jwt' | 'base64' | 'binary' | 'time';

export interface TimeReading {
  date: Date;
  seconds: string;
  milliseconds: string;
  iso: string;
}
export interface JwtReading {
  header: string;
  payload: string;
  /** The registered times it carries. */
  times: { claim: 'iat' | 'nbf' | 'exp'; date: Date }[];
}
export type Reading =
  | { kind: 'text'; text: string }
  | { kind: 'jwt'; jwt: JwtReading }
  | { kind: 'time'; time: TimeReading }
  | { kind: 'problem'; problem: Problem; bytes?: number };

/** JSON with two-space indents. Only the space between tokens changes, so long
 * numbers and repeated keys stay as they were. `text` must be valid JSON. */
function indent(text: string): string {
  let out = '';
  let depth = 0;
  const line = () => `\n${'  '.repeat(depth)}`;
  const tokens =
    text.match(/"(?:[^"\\]|\\.)*"|[{}[\],:]|[^\s{}[\],:"]+/g) ?? [];
  tokens.forEach((token, i) => {
    if (token === '{' || token === '[') {
      depth += 1;
      const empty = tokens[i + 1] === '}' || tokens[i + 1] === ']';
      out += empty ? token : token + line();
    } else if (token === '}' || token === ']') {
      depth -= 1;
      const empty = tokens[i - 1] === '{' || tokens[i - 1] === '[';
      out += empty ? token : line() + token;
    } else if (token === ',') out += token + line();
    else if (token === ':') out += ': ';
    else out += token;
  });
  return out;
}

const parses = (text: string) => {
  try {
    JSON.parse(text);
    return true;
  } catch {
    return false;
  }
};

/** The text as indented JSON, or null. A line break inside a string, which a
 * selection of a wrapped line can hold, is taken out. */
export function formatJson(text: string): string | null {
  for (const candidate of [text, text.replace(/\r?\n/g, '')])
    if (parses(candidate)) return indent(candidate);
  return null;
}

/** The bytes of Base64 or Base64url text, with or without padding. */
function base64Bytes(text: string): Uint8Array | null {
  const clean = text
    .replace(/\s+/g, '')
    .replace(/-/g, '+')
    .replace(/_/g, '/')
    .replace(/={1,2}$/, '');
  if (!clean || !/^[A-Za-z0-9+/]+$/.test(clean) || clean.length % 4 === 1)
    return null;
  return Uint8Array.from(atob(clean), (c) => c.charCodeAt(0));
}

function utf8(bytes: Uint8Array): string | null {
  try {
    const text = new TextDecoder('utf-8', { fatal: true }).decode(bytes);
    // Control characters other than tab and line ends mean it isn't text.
    return /[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/.test(text) ? null : text;
  } catch {
    return null;
  }
}

function readBase64(text: string): Reading {
  const bytes = base64Bytes(text);
  if (!bytes) return { kind: 'problem', problem: 'base64' };
  const decoded = utf8(bytes);
  if (decoded === null)
    return { kind: 'problem', problem: 'binary', bytes: bytes.length };
  return { kind: 'text', text: formatJsonObject(decoded) ?? decoded };
}

/** Indented when it is a JSON object or list; a bare number stays as it is. */
const formatJsonObject = (text: string) =>
  /^\s*[[{]/.test(text) ? formatJson(text) : null;

/** The parts of a JWT, read and not verified. */
export function readJwt(text: string): JwtReading | null {
  const parts = text
    .replace(/\s+/g, '')
    .replace(/^Bearer/i, '')
    .split('.');
  if (parts.length !== 3) return null;
  const [header, payload] = parts.slice(0, 2).map((part) => {
    const bytes = base64Bytes(part);
    return bytes && utf8(bytes);
  });
  if (!header || !payload) return null;
  const shownHeader = formatJsonObject(header);
  const shownPayload = formatJsonObject(payload);
  if (!shownHeader || !shownPayload) return null;
  const claims = JSON.parse(payload) as Record<string, unknown>;
  const times = (['iat', 'nbf', 'exp'] as const).flatMap((claim) => {
    const value = claims[claim];
    const date = typeof value === 'number' ? new Date(value * 1000) : null;
    return date && !Number.isNaN(date.getTime()) ? [{ claim, date }] : [];
  });
  return { header: shownHeader, payload: shownPayload, times };
}

/** Digits by unit: seconds, milliseconds, microseconds or nanoseconds. */
function unixDate(text: string): Date | null {
  const match = /^(-?)(\d{1,19})(?:\.\d+)?$/.exec(text);
  if (!match) return null;
  const digits = match[2].length;
  const value = Number(text);
  const ms =
    digits <= 11
      ? value * 1000
      : digits <= 14
        ? value
        : digits <= 17
          ? value / 1e3
          : value / 1e6;
  return new Date(Math.floor(ms));
}

/** A Unix time as a date, or a date (ISO 8601) as Unix time. */
export function readTime(text: string): TimeReading | null {
  const clean = text.trim();
  const date =
    unixDate(clean) ??
    (/^\d{4}-\d{2}-\d{2}([T ]\d{2}:\d{2}(:\d{2}([.,]\d+)?)?\s?(Z|[+-]\d{2}:?\d{2})?)?$/i.test(
      clean,
    )
      ? new Date(clean.replace(',', '.'))
      : null);
  if (!date || Number.isNaN(date.getTime())) return null;
  return {
    date,
    seconds: String(Math.floor(date.getTime() / 1000)),
    milliseconds: String(date.getTime()),
    iso: date.toISOString(),
  };
}

export function read(tool: Tool, text: string): Reading {
  if (!text.trim()) return { kind: 'problem', problem: 'empty' };
  if (tool === 'base64') return readBase64(text);
  if (tool === 'json') {
    const json = formatJson(text);
    return json === null
      ? { kind: 'problem', problem: 'json' }
      : { kind: 'text', text: json };
  }
  if (tool === 'jwt') {
    const jwt = readJwt(text);
    return jwt ? { kind: 'jwt', jwt } : { kind: 'problem', problem: 'jwt' };
  }
  const time = readTime(text);
  return time ? { kind: 'time', time } : { kind: 'problem', problem: 'time' };
}

/** Longer texts are not looked at just to name a menu item. */
const SUGGEST_MAX = 200_000;

/** The tool a text is plainly meant for, or null. Stricter than `read`: a word
 * can pass as Base64 and any number as a time. */
export function suggestTool(text: string): Tool | null {
  const clean = text.trim();
  if (!clean || clean.length > SUGGEST_MAX) return null;
  if (formatJsonObject(clean)) return 'json';
  if (readJwt(clean)) return 'jwt';
  // From 2001 to 2286 in seconds or milliseconds.
  if (/^(\d{10}|\d{13})$/.test(clean)) return 'time';
  const compact = clean.replace(/\s+/g, '');
  if (
    compact.length >= 12 &&
    compact.length % 4 === 0 &&
    /[A-Z]/.test(compact) &&
    /[a-z]/.test(compact) &&
    readBase64(compact).kind === 'text'
  )
    return 'base64';
  return null;
}
