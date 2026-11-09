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

/** The right-click menu of a tab or a panel header. */
export function SessionMenu({
  at,
  onRename,
  onOpenInKecode,
  onClose,
}: {
  at: { x: number; y: number };
  onRename: () => void;
  /** Set when the session's folder can be opened in kecode. */
  onOpenInKecode?: () => void;
  onClose: () => void;
}) {
  const item = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    item.current?.focus();
    const close = () => onClose();
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onClose();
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
      {onOpenInKecode ? (
        <button
          type="button"
          role="menuitem"
          onClick={() => {
            onClose();
            onOpenInKecode();
          }}
        >
          {t('tab.openInKecode')}
        </button>
      ) : null}
    </div>
  );
}
