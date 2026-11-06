import { useEffect, useRef, useState } from 'react';
import type { PointerEvent as ReactPointerEvent } from 'react';
import { Shield, X } from 'lucide-react';
import type { Session } from '../types';
import { workspace } from '../workspace';
import { ShellIcon } from './ui';

/** Further than this and a press on a tab is a drag, not a click. */
const DRAG_THRESHOLD = 6;

/** One tab of the title bar: click selects, double-click renames, drag reorders. */
export default function SessionTab({
  session,
  selected,
  inView,
}: {
  session: Session;
  selected: boolean;
  inView: boolean;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const cancelled = useRef(false);
  const renaming = draft !== null;
  useEffect(() => {
    if (renaming) input.current?.select();
  }, [renaming]);

  function commit() {
    const name = draft?.trim();
    setDraft(null);
    if (!cancelled.current && name && name !== session.name)
      void workspace.renameSession(session.id, name);
    cancelled.current = false;
  }

  function startDrag(start: ReactPointerEvent) {
    if (
      start.button !== 0 ||
      renaming ||
      (start.target as Element).closest('button')
    )
      return;
    const { clientX, clientY } = start;
    let dragging = false;
    const move = (event: PointerEvent) => {
      dragging ||=
        Math.hypot(event.clientX - clientX, event.clientY - clientY) >
        DRAG_THRESHOLD;
      if (!dragging) return;
      const over = document
        .elementFromPoint(event.clientX, event.clientY)
        ?.closest<HTMLElement>('[data-tab-id]');
      if (over?.dataset.tabId) workspace.moveSessionTo(session.id, over.dataset.tabId);
    };
    const end = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', end);
      window.removeEventListener('pointercancel', end);
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', end);
    window.addEventListener('pointercancel', end);
  }

  return (
    <div
      role="tab"
      tabIndex={0}
      aria-selected={selected}
      data-tab-id={session.id}
      className={`top-tab ${selected ? 'active' : ''} ${inView && !selected ? 'in-view' : ''} ${session.permission !== 'user' ? 'elevated' : ''}`}
      onClick={() => workspace.selectSession(session.id)}
      onDoubleClick={() => setDraft(session.name)}
      onPointerDown={startDrag}
      onKeyDown={(event) => {
        if (
          event.target === event.currentTarget &&
          (event.key === 'Enter' || event.key === ' ')
        ) {
          event.preventDefault();
          workspace.selectSession(session.id);
        }
      }}
    >
      <ShellIcon small shell={session.shell} />
      {renaming ? (
        <input
          ref={input}
          className="tab-rename"
          aria-label={`Rename ${session.name}`}
          value={draft}
          maxLength={60}
          spellCheck={false}
          onChange={(event) => setDraft(event.target.value)}
          onClick={(event) => event.stopPropagation()}
          onDoubleClick={(event) => event.stopPropagation()}
          onBlur={commit}
          onKeyDown={(event) => {
            event.stopPropagation();
            if (event.key === 'Enter') event.currentTarget.blur();
            if (event.key === 'Escape') {
              cancelled.current = true;
              event.currentTarget.blur();
            }
          }}
        />
      ) : (
        <span className="tab-name">{session.name}</span>
      )}
      {session.permission !== 'user' ? (
        <Shield size={12} className="tab-shield" aria-hidden="true" />
      ) : null}
      <i
        className={`tab-status ${session.status === 'running' ? 'on' : ''}`}
        aria-hidden="true"
      />
      <button
        type="button"
        aria-label={`Close ${session.name} tab`}
        title="Close session"
        onClick={(event) => {
          event.stopPropagation();
          void workspace.closeSession(session.id);
        }}
      >
        <X size={12} />
      </button>
    </div>
  );
}
