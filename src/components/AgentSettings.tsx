import { useEffect, useState } from 'react';
import { Bell, CheckCircle2, LoaderCircle } from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import type { AgentStatus, Settings } from '../types';
import { useWorkspace, workspace } from '../workspace';
import { Badge, Modal, NumberSetting, Switch } from './ui';
import { t } from '../i18n';
import { SHOW_AGENTS_BOARD } from '../features';

type Tool = 'claude' | 'codex';

/** What each button puts in its tool's settings file. */
const CHANGE: Record<Tool, string> = {
  claude: '"preferredNotifChannel": "iterm2_with_bell"',
  codex: '[tui]\nnotifications = true',
};

/** The change a button makes, shown word for word before it is made. */
function Change({ tool, file }: { tool: Tool; file: string }) {
  return (
    <>
      <p>{t('agents.change')}</p>
      <pre className="agent-change" dir="ltr">
        {`${file}\n\n${CHANGE[tool]}`}
      </pre>
      <p>{t('agents.backup', { file: `${file}.bak` })}</p>
    </>
  );
}

/**
 * Sounds for attention requests, and the card that sets up Claude Code and
 * Codex to send them. Each button shows its tool's state and changes nothing
 * until the user has read the change and confirmed it.
 */
export default function AgentSettings() {
  const { settings } = useWorkspace();
  const [status, setStatus] = useState<AgentStatus | null>(null);
  const [confirm, setConfirm] = useState<Tool | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!desktop) return;
    void api
      .agentStatus()
      .then(setStatus)
      .catch(() => {});
  }, []);

  function save(patch: Partial<Settings>) {
    setError(null);
    workspace.saveSettings(patch).catch((e) => setError(errorMessage(e)));
  }

  async function apply(tool: Tool) {
    setBusy(true);
    setError(null);
    try {
      setStatus(
        await (tool === 'claude'
          ? api.configureClaude()
          : api.configureCodex()),
      );
      setConfirm(null);
      workspace.notify(t('agents.done'));
    } catch (e) {
      setConfirm(null);
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  const row = (tool: Tool) => {
    const state = status?.[tool];
    const name = t(tool === 'claude' ? 'agents.claude' : 'agents.codex');
    return (
      <div className="settings-row settings-control" key={tool}>
        <div>
          <h3 className="settings-heading-badge">
            {name}
            {state?.configured ? (
              <Badge tone="success">{t('agents.configured')}</Badge>
            ) : state && !state.found ? (
              <Badge>{t('agents.notFound')}</Badge>
            ) : (
              <Badge>{t('agents.notConfigured')}</Badge>
            )}
          </h3>
          <p>
            {t(tool === 'claude' ? 'agents.claudeNote' : 'agents.codexNote')}
          </p>
        </div>
        <button
          type="button"
          className="button button-secondary"
          disabled={
            !state || state.configured || (tool === 'codex' && !state.found)
          }
          onClick={() => {
            setError(null);
            setConfirm(tool);
          }}
        >
          {state?.configured ? <CheckCircle2 size={15} /> : <Bell size={15} />}
          {state?.configured
            ? t('agents.configured')
            : t('agents.setUp', { name })}
        </button>
      </div>
    );
  };

  return (
    <section className="settings-block">
      <h2 className="block-title">{t('agents.title')}</h2>
      <div className="settings-list">
        <div className="settings-row settings-control">
          <div>
            <h3>{t('agents.attentionSound')}</h3>
            <p>{t('agents.attentionSoundNote')}</p>
          </div>
          <Switch
            label={t('agents.attentionSound')}
            checked={settings.attentionSound}
            onChange={(attentionSound) => save({ attentionSound })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('agents.doneSound')}</h3>
            <p>{t('agents.doneSoundNote')}</p>
          </div>
          <Switch
            label={t('agents.doneSound')}
            checked={settings.doneSound}
            onChange={(doneSound) => save({ doneSound })}
          />
        </div>
        {SHOW_AGENTS_BOARD ? (
          <div className="settings-row settings-control">
            <div>
              <h3>
                <label htmlFor="max-agents">{t('agents.maxAgents')}</label>
              </h3>
              <p>{t('agents.maxAgentsNote')}</p>
            </div>
            <NumberSetting
              id="max-agents"
              value={settings.maxAgents}
              min={1}
              max={8}
              step={1}
              onSave={(maxAgents) => save({ maxAgents })}
            />
          </div>
        ) : null}
        {/* Tasks started before the board was hidden can still ask, so a
 switch left on can always be turned off. */}
        {SHOW_AGENTS_BOARD || settings.agentQuestions ? (
          <div className="settings-row settings-control">
            <div>
              <h3>{t('agents.questions')}</h3>
              <p>{t('agents.questionsNote')}</p>
            </div>
            <Switch
              label={t('agents.questions')}
              checked={settings.agentQuestions}
              onChange={(agentQuestions) => save({ agentQuestions })}
            />
          </div>
        ) : null}
        <div className="settings-row settings-stacked">
          <div>
            <h3>{t('agents.cardTitle')}</h3>
            <p>{t('agents.cardNote')}</p>
          </div>
        </div>
        {row('claude')}
        {row('codex')}
      </div>
      {error ? (
        <p className="settings-error" role="alert">
          {error}
        </p>
      ) : null}
      {confirm && status ? (
        <Modal
          title={t('agents.confirmTitle', {
            name: t(confirm === 'claude' ? 'agents.claude' : 'agents.codex'),
          })}
          onClose={() => {
            if (!busy) setConfirm(null);
          }}
        >
          <div className="confirm-body">
            <Change tool={confirm} file={status[confirm].file} />
          </div>
          <div className="form-footer">
            <button
              className="button button-secondary"
              disabled={busy}
              onClick={() => setConfirm(null)}
            >
              {t('common.cancel')}
            </button>
            <button
              className="button button-primary"
              disabled={busy}
              onClick={() => void apply(confirm)}
            >
              {busy ? <LoaderCircle size={14} className="spin" /> : null}
              {t('agents.confirm')}
            </button>
          </div>
        </Modal>
      ) : null}
    </section>
  );
}
