import { useState } from 'react';
import type { PointerEvent as ReactPointerEvent } from 'react';
import { Shield, X } from 'lucide-react';
import type { Session } from '../types';
import { hostIdOf, isSsh } from '../types';
import { useWorkspace, workspace } from '../workspace';
import { RenameInput, SessionMenu } from './RenameInput';
import { kecodeFolder } from '../kecode';
import { ShellIcon } from './ui';
import CommandMark from './CommandMark';
import { t } from '../i18n';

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
  const { renaming: target, hosts } = useWorkspace();
  const tint = isSsh(session.shell)
    ? hosts.find((h) => h.id === hostIdOf(session.shell))?.groupColor
    : undefined;
  const renaming = target?.id === session.id && target.where === 'tab';
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);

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
      if (over?.dataset.tabId)
        workspace.moveSessionTo(session.id, over.dataset.tabId);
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
      onDoubleClick={() => workspace.startRename(session.id, 'tab')}
      onContextMenu={(event) => {
        event.preventDefault();
        setMenu({ x: event.clientX, y: event.clientY });
      }}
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
      <ShellIcon small shell={session.shell} tint={tint} />
      <CommandMark session={session} />
      {renaming ? (
        <RenameInput session={session} className="tab-rename" />
      ) : (
        <bdi className="tab-name">{session.name}</bdi>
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
        aria-label={t('tab.close', { name: session.name })}
        title={t('tab.closeSession')}
        onClick={(event) => {
          event.stopPropagation();
          void workspace.closeSession(session.id);
        }}
      >
        <X size={12} />
      </button>
      {menu ? (
        <SessionMenu
          at={menu}
          onClose={() => setMenu(null)}
          onRename={() => workspace.startRename(session.id, 'tab')}
          onOpenInKecode={
            kecodeFolder(session)
              ? () => void workspace.openInKecode(kecodeFolder(session) ?? '')
              : undefined
          }
        />
      ) : null}
    </div>
  );
}
