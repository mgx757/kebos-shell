import { useEffect, useMemo, useRef, useState } from 'react';
import { Regex, X } from 'lucide-react';
import { useWorkspace, workspace } from '../workspace';
import type { Session } from '../types';
import { IconButton } from './ui';
import { useTabDot } from '../useTabDot';
import { t } from '../i18n';
import {
  MAX_RESULTS,
  compileMatcher,
  runSearch,
  snippet,
  type Hit,
  type Source,
} from '../searchAll';
import { lineText, terminalOf } from '../terminalRegistry';

/** Shows a result: switches to its tab (and group), scrolls to the line and
 * selects the match so that it stands out. */
function jumpTo(hit: Hit) {
  workspace.closeSearchAll();
  workspace.selectSession(hit.sessionId);
  // The tab's panel may only now be shown and fitted.
  window.setTimeout(() => {
    const term = terminalOf(hit.sessionId);
    if (!term) return;
    term.scrollToLine(Math.max(0, hit.row - 5));
    term.select(hit.start, hit.row, hit.end - hit.start);
    term.focus();
  }, 80);
}

function GroupHeading({ session, count }: { session: Session; count: number }) {
  const { dot, label } = useTabDot(session);
  return (
    <h3 className="search-all-group">
      <i
        className="tab-status on"
        data-dot={dot}
        role="img"
        aria-label={label}
      />
      <bdi>{session.name}</bdi>
      <small>{t('searchAll.matches', { count })}</small>
    </h3>
  );
}

export default function SearchAll() {
  const { sessions } = useWorkspace();
  const [query, setQuery] = useState('');
  const [regex, setRegex] = useState(false);
  const [hits, setHits] = useState<Hit[]>([]);
  const [done, setDone] = useState(true);
  const input = useRef<HTMLInputElement>(null);
  const tabs = useMemo(() => sessions.filter((s) => !s.projectId), [sessions]);
  const matcher = useMemo(() => compileMatcher(query, regex), [query, regex]);

  useEffect(() => input.current?.focus(), []);

  useEffect(() => {
    if (!matcher.ok) {
      setHits([]);
      setDone(true);
      return;
    }
    const sources: Source[] = [];
    for (const session of tabs) {
      const term = terminalOf(session.id);
      if (term)
        sources.push({
          id: session.id,
          count: term.buffer.active.length,
          line: (row) => lineText(term, row),
        });
    }
    setDone(false);
    return runSearch(
      sources,
      matcher,
      (found, finished) => {
        setHits(found);
        setDone(finished);
      },
      (work) => requestAnimationFrame(work),
    );
  }, [matcher, tabs]);

  const groups = useMemo(
    () =>
      tabs
        .map((session) => ({
          session,
          hits: hits.filter((hit) => hit.sessionId === session.id),
        }))
        .filter((group) => group.hits.length > 0),
    [tabs, hits],
  );

  const status = !query
    ? ''
    : !matcher.ok
      ? t('searchAll.badPattern', { error: matcher.error })
      : !done
        ? t('searchAll.searching')
        : hits.length === 0
          ? t('searchAll.none')
          : hits.length >= MAX_RESULTS
            ? t('searchAll.limit', { count: MAX_RESULTS })
            : t('searchAll.matches', { count: hits.length });

  return (
    <div
      className="search-all"
      role="search"
      aria-label={t('searchAll.label')}
      onKeyDown={(event) => {
        if (event.key === 'Escape') {
          event.stopPropagation();
          workspace.closeSearchAll();
        }
      }}
    >
      <div className="search-all-bar">
        <input
          ref={input}
          aria-label={t('searchAll.label')}
          placeholder={t('searchAll.placeholder')}
          spellCheck={false}
          dir="auto"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
        <IconButton
          label={t('searchAll.regex')}
          aria-pressed={regex}
          className={regex ? 'pressed' : ''}
          onClick={() => setRegex(!regex)}
        >
          <Regex size={15} />
        </IconButton>
        <IconButton
          label={t('searchAll.close')}
          onClick={() => workspace.closeSearchAll()}
        >
          <X size={14} />
        </IconButton>
      </div>
      <p className="search-all-status" role="status">
        {status}
      </p>
      <div className="search-all-results" aria-label={t('searchAll.results')}>
        {groups.map(({ session, hits: group }) => (
          <section key={session.id}>
            <GroupHeading session={session} count={group.length} />
            <ul>
              {group.map((hit) => {
                const { head, match, tail } = snippet(
                  hit.text,
                  hit.start,
                  hit.end,
                );
                return (
                  <li key={`${hit.row}`}>
                    <button type="button" onClick={() => jumpTo(hit)}>
                      <small>{t('searchAll.line', { n: hit.row + 1 })}</small>
                      <span dir="ltr">
                        {head}
                        <mark>{match}</mark>
                        {tail}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </section>
        ))}
      </div>
    </div>
  );
}
