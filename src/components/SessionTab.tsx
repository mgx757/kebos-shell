import { useState } from 'react';
import type { PointerEvent as ReactPointerEvent } from 'react';
import { Pin, Shield, X } from 'lucide-react';
import type { Session } from '../types';
import { canPin, hostIdOf, isSsh } from '../types';
import { useWorkspace, workspace } from '../workspace';
import { RenameInput, SessionMenu } from './RenameInput';
import { ShellIcon } from './ui';
import { useTabDot } from '../useTabDot';
import { shortBranch, useGitBranch } from '../useGitBranch';
import { shortTabName } from '../shortName';
import { exportOutput } from '../exportOutput';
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
  const { dot, label } = useTabDot(session);
  const git = useGitBranch(session, selected || inView);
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
      className={`top-tab ${selected ? 'active' : ''} ${inView && !selected ? 'in-view' : ''} ${session.permission !== 'user' ? 'elevated' : ''} ${session.pinned ? 'pinned' : ''}`}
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
      {session.pinned ? (
        <Pin
          size={11}
          className="tab-pin"
          role="img"
          aria-label={session.hosted ? t('tab.pinned') : t('tab.pinWaiting')}
        >
          <title>
            {session.hosted ? t('tab.pinned') : t('tab.pinWaiting')}
          </title>
        </Pin>
      ) : null}
      <ShellIcon small shell={session.shell} tint={tint} />
      {renaming ? (
        <RenameInput session={session} className="tab-rename" />
      ) : (
        <bdi className="tab-name" title={session.name}>
          {shortTabName(session.name, session.shell)}
        </bdi>
      )}
      {git && !renaming ? (
        <span
          className="tab-branch"
          dir="ltr"
          title={`${t(git.detached ? 'tab.detachedTitle' : 'tab.branchTitle', {
            branch: git.branch,
            folder: git.root,
          })}${git.dirty ? ` · ${t('tab.uncommitted')}` : ''}`}
        >
          {shortBranch(git.branch)}
          {git.dirty ? (
            <i
              className="tab-branch-dot"
              role="img"
              aria-label={t('tab.uncommitted')}
            />
          ) : null}
        </span>
      ) : null}
      {session.permission !== 'user' ? (
        <Shield size={12} className="tab-shield" aria-hidden="true" />
      ) : null}
      <i
        className={`tab-status ${session.status === 'running' ? 'on' : ''}`}
        data-dot={dot}
        role="img"
        aria-label={label}
        title={label}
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
          onSaveOutput={() => void exportOutput(session.id, session.name)}
          pin={
            canPin(session)
              ? {
                  pinned: Boolean(session.pinned),
                  hosted: Boolean(session.hosted),
                  onToggle: () =>
                    void workspace.pinSession(session.id, !session.pinned),
                }
              : undefined
          }
        />
      ) : null}
    </div>
  );
}
