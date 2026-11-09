import { useEffect, useRef, useState } from 'react';
import type { Session } from '../types';
import { workspace } from '../workspace';
import { t } from '../i18n';

/** Inline rename: Enter or leaving the field saves, Escape cancels. */
export function RenameInput({
  session,
  className,
}: {
  session: Session;
  className: string;
}) {
  const [draft, setDraft] = useState(session.name);
  const input = useRef<HTMLInputElement>(null);
  const cancelled = useRef(false);
  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, []);

  function commit() {
    const name = draft.trim();
    workspace.stopRename();
    if (!cancelled.current && name && name !== session.name)
      void workspace.renameSession(session.id, name);
  }

  return (
    <input
      ref={input}
      className={className}
      aria-label={t('rename.label', { name: session.name })}
      value={draft}
      maxLength={60}
      spellCheck={false}
      onChange={(event) => setDraft(event.target.value)}
      onClick={(event) => event.stopPropagation()}
      onDoubleClick={(event) => event.stopPropagation()}
      onMouseDown={(event) => event.stopPropagation()}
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
  );
}

/** The right-click menu of a tab: rename, and pin when the session can be. */
export function SessionMenu({
  at,
  onRename,
  onSaveOutput,
  onClose,
  pin,
}: {
  at: { x: number; y: number };
  onRename: () => void;
  onSaveOutput?: () => void;
  onClose: () => void;
  /** Absent for sessions that can't be pinned (administrator, SSH). */
  pin?: { pinned: boolean; hosted: boolean; onToggle: () => void };
}) {
  const item = useRef<HTMLButtonElement>(null);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    item.current?.focus();
    const close = () => onClose();
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onClose();
      if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
      event.preventDefault();
      const items = [
        ...(box.current?.querySelectorAll<HTMLButtonElement>(
          '[role="menuitem"]',
        ) ?? []),
      ];
      const at = items.indexOf(document.activeElement as HTMLButtonElement);
      const step = event.key === 'ArrowDown' ? 1 : -1;
      items[(at + step + items.length) % items.length]?.focus();
    };
    window.addEventListener('pointerdown', close);
    window.addEventListener('blur', close);
    window.addEventListener('keydown', key);
    return () => {
      window.removeEventListener('pointerdown', close);
      window.removeEventListener('blur', close);
      window.removeEventListener('keydown', key);
    };
  }, [onClose]);
  return (
    <div
      ref={box}
      className="context-menu"
      role="menu"
      style={{ left: at.x, top: at.y }}
      onPointerDown={(event) => event.stopPropagation()}
    >
      <button
        ref={item}
        type="button"
        role="menuitem"
        onClick={() => {
          onClose();
          onRename();
        }}
      >
        {t('rename.menu')}
      </button>
      {onSaveOutput ? (
        <button
          type="button"
          role="menuitem"
          onClick={() => {
            onClose();
            onSaveOutput();
          }}
        >
          {t('exportOutput.menu')}
        </button>
      ) : null}
      {pin ? (
        <button
          type="button"
          role="menuitem"
          onClick={() => {
            onClose();
            pin.onToggle();
          }}
        >
          {pin.pinned ? t('tab.unpin') : t('tab.pin')}
        </button>
      ) : null}
    </div>
  );
}
