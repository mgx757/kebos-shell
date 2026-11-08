import { useEffect, useRef, useState } from 'react';
import type { SearchAddon, ISearchOptions } from '@xterm/addon-search';
import { activeScheme, searchDecorations } from '../theme';
import { useWorkspace } from '../workspace';
import { CaseSensitive, ChevronDown, ChevronUp, X } from 'lucide-react';
import { IconButton } from './ui';
import { t } from '../i18n';

export default function SearchBar({
  search,
  onClose,
}: {
  search: SearchAddon;
  onClose: () => void;
}) {
  const [query, setQuery] = useState('');
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [found, setFound] = useState({ index: -1, count: 0 });
  const input = useRef<HTMLInputElement>(null);
  // Colours come from the terminal's scheme, so they stay readable in all of them.
  const { terminalScheme, customScheme } = useWorkspace().settings;
  const decorations = searchDecorations(
    activeScheme({ terminalScheme, customScheme }),
  );
  const options: ISearchOptions = { caseSensitive, decorations };

  useEffect(() => {
    input.current?.focus();
    const results = search.onDidChangeResults(({ resultIndex, resultCount }) =>
      setFound({ index: resultIndex, count: resultCount }),
    );
    return () => {
      results.dispose();
      search.clearDecorations();
    };
  }, [search]);

  useEffect(() => {
    if (query) search.findNext(query, { ...options, incremental: true });
    else {
      search.clearDecorations();
      setFound({ index: -1, count: 0 });
    }
    // `options` is rebuilt each render from the two values listed here.
  }, [query, caseSensitive, search]);

  const go = (backwards: boolean) => {
    if (!query) return;
    if (backwards) search.findPrevious(query, options);
    else search.findNext(query, options);
  };
  // Past its highlight limit the addon counts matches but numbers none of them.
  const status = !query
    ? ''
    : found.count === 0
      ? t('search.none')
      : found.index < 0
        ? t('search.atLeast', { count: found.count })
        : t('search.position', { index: found.index + 1, count: found.count });

  return (
    <div className="terminal-search" role="search">
      <input
        ref={input}
        aria-label={t('search.label')}
        placeholder={t('search.placeholder')}
        spellCheck={false}
        value={query}
        onChange={(event) => setQuery(event.target.value)}
        onKeyDown={(event) => {
          event.stopPropagation();
          if (event.key === 'Enter') {
            event.preventDefault();
            go(event.shiftKey);
          }
          if (event.key === 'Escape') onClose();
        }}
      />
      <span className="search-count" role="status">
        {status}
      </span>
      <IconButton
        label={t('search.matchCase')}
        aria-pressed={caseSensitive}
        className={caseSensitive ? 'pressed' : ''}
        onClick={() => {
          // The addon only highlights again for a new term: it stores new options
          // before it compares them with the old ones. This clears its cached term.
          search.clearDecorations();
          setCaseSensitive(!caseSensitive);
        }}
      >
        <CaseSensitive size={15} />
      </IconButton>
      <IconButton label={t('search.previous')} onClick={() => go(true)}>
        <ChevronUp size={15} />
      </IconButton>
      <IconButton label={t('search.next')} onClick={() => go(false)}>
        <ChevronDown size={15} />
      </IconButton>
      <IconButton label={t('search.close')} onClick={onClose}>
        <X size={14} />
      </IconButton>
    </div>
  );
}
