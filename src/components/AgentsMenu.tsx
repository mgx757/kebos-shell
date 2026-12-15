import { useEffect, useRef, useState } from 'react';
import { BotMessageSquare } from 'lucide-react';
import { t } from '../i18n';
import { useAgentTabs, type AgentTab } from '../useAgentTabs';
import { useTabDot } from '../useTabDot';
import { useWorkspace, workspace } from '../workspace';

function AgentRow({ tab, onPick }: { tab: AgentTab; onPick: () => void }) {
  const { dot, label } = useTabDot(tab.session);
  const folder = tab.session.cwd ?? tab.session.directory;
  return (
    <li>
      <button
        type="button"
        role="menuitem"
        className="agent-row"
        onClick={() => {
          workspace.selectSession(tab.session.id);
          onPick();
        }}
      >
        <i
          className="tab-status on"
          data-dot={dot}
          role="img"
          aria-label={label}
          title={label}
        />
        <span className="agent-name">{tab.agent}</span>
        <bdi className="agent-tab">{tab.session.name}</bdi>
        <bdi className="agent-folder" dir="ltr">
          {folder}
        </bdi>
        <small className={`agent-state agent-${dot}`}>{label}</small>
      </button>
    </li>
  );
}

/**
 * The agents running in tabs, from the title bar: each with whether it is
 * working, waiting for an answer or done. Choosing one opens its tab.
 */
export default function AgentsMenu() {
  const tabs = useAgentTabs();
  const { attention } = useWorkspace();
  const asking = tabs.some((tab) => attention[tab.session.id] !== undefined);
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (event: PointerEvent) => {
      if (!box.current?.contains(event.target as Node)) setOpen(false);
    };
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setOpen(false);
    };
    window.addEventListener('pointerdown', close);
    window.addEventListener('keydown', key);
    return () => {
      window.removeEventListener('pointerdown', close);
      window.removeEventListener('keydown', key);
    };
  }, [open]);
  return (
    <div className="agents-menu" ref={box}>
      <button
        type="button"
        className={`title-pill ${open ? 'pressed' : ''} ${tabs.length ? 'has-count' : ''} ${asking ? 'asking' : ''}`}
        aria-label={t('agentTabs.title', { count: tabs.length })}
        title={t('agentTabs.title', { count: tabs.length })}
        aria-expanded={open}
        onClick={() => setOpen((o) => !o)}
      >
        <BotMessageSquare size={15} strokeWidth={1.8} />
        {tabs.length > 0 ? (
          <span className="title-pill-count">{tabs.length}</span>
        ) : null}
        {asking ? <i className="title-pill-alert" aria-hidden="true" /> : null}
      </button>
      {open ? (
        <div
          className="agents-pop"
          role="menu"
          aria-label={t('agentTabs.label')}
        >
          <header>{t('agentTabs.label')}</header>
          {tabs.length === 0 ? (
            <p className="changes-note">{t('agentTabs.none')}</p>
          ) : (
            <ul>
              {tabs.map((tab) => (
                <AgentRow
                  key={tab.session.id}
                  tab={tab}
                  onPick={() => setOpen(false)}
                />
              ))}
            </ul>
          )}
        </div>
      ) : null}
    </div>
  );
}
