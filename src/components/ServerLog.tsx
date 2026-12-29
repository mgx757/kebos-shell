import { useLayoutEffect, useRef } from 'react';

/** Log lines, newest at the bottom. New ones stay in view unless the user has
 * scrolled up to read. */
export function LogLines({
  lines,
  short = false,
}: {
  lines: string[];
  short?: boolean;
}) {
  const ref = useRef<HTMLPreElement>(null);
  const stick = useRef(true);
  useLayoutEffect(() => {
    if (ref.current && stick.current)
      ref.current.scrollTop = ref.current.scrollHeight;
  }, [lines]);
  return (
    <pre
      className={`server-log ${short ? 'server-log-short' : ''}`}
      dir="ltr"
      tabIndex={0}
      ref={ref}
      onScroll={(event) => {
        const el = event.currentTarget;
        stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
      }}
    >
      {lines.join('\n')}
    </pre>
  );
}
