import { useEffect, useState } from 'react';
import type { FormEvent } from 'react';
import { open } from '@tauri-apps/plugin-dialog';
import { FolderOpen, LoaderCircle } from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import { t } from '../i18n';
import type { AgentKind, TaskPreparation } from '../types';
import { isSsh, isWsl } from '../types';
import { useWorkspace } from '../workspace';
import { Modal } from './ui';

export const AGENT_NAMES: Record<AgentKind, string> = {
  claude: 'Claude',
  codex: 'Codex',
};

/** The form that gives one or both agents a task. */
export default function NewAgentTask({
  onClose,
  onStarted,
}: {
  onClose: () => void;
  onStarted: () => void;
}) {
  const { projects, sessions, panes, focusedPane } = useWorkspace();
  // The folder in view, or else the first project.
  const [directory, setDirectory] = useState(() => {
    const current = sessions.find((s) => s.id === panes[focusedPane]);
    const local =
      current && !isSsh(current.shell) && !isWsl(current.shell)
        ? (current.cwd ?? current.directory)
        : null;
    return local ?? projects[0]?.directory ?? '';
  });
  const [prompt, setPrompt] = useState('');
  const [agents, setAgents] = useState<AgentKind[]>(['claude']);
  const [ready, setReady] = useState<TaskPreparation | null>(null);
  const [copyEnv, setCopyEnv] = useState<boolean | null>(null);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setReady(null);
    setError(null);
    const folder = directory.trim();
    if (!desktop || !folder) return;
    let current = true;
    const timer = window.setTimeout(() => {
      api
        .agentTaskPrepare(folder)
        .then((next) => {
          if (!current) return;
          setReady(next);
          setCopyEnv(next.copyEnv);
        })
        .catch((e) => current && setError(errorMessage(e)));
    }, 300);
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [directory]);

  async function browse() {
    try {
      const selected = await open({ directory: true, multiple: false });
      if (typeof selected === 'string') setDirectory(selected);
    } catch (e) {
      setError(errorMessage(e));
    }
  }
  const asksEnv = !!ready && ready.envFiles.length > 0;
  const complete =
    !!ready &&
    prompt.trim() !== '' &&
    agents.length > 0 &&
    (!asksEnv || copyEnv !== null);
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!complete) return;
    setStarting(true);
    setError(null);
    try {
      await api.agentTaskCreate({
        directory: directory.trim(),
        title: '',
        prompt,
        agents,
        copyEnv: asksEnv ? copyEnv : null,
      });
      onStarted();
    } catch (e) {
      setError(errorMessage(e));
      setStarting(false);
    }
  }
  const toggle = (agent: AgentKind) =>
    setAgents((list) =>
      list.includes(agent) ? list.filter((a) => a !== agent) : [...list, agent],
    );
  return (
    <Modal title={t('board.form.title')} onClose={onClose}>
      <form className="project-form" onSubmit={(e) => void submit(e)}>
        <div className="form-field">
          <label htmlFor="agent-task-prompt">{t('board.form.prompt')}</label>
          <textarea
            id="agent-task-prompt"
            rows={5}
            // Empty, it follows the page, so the hint reads the right way.
            dir={prompt ? 'auto' : undefined}
            maxLength={16000}
            placeholder={t('board.form.promptHint')}
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
          />
        </div>
        <div className="form-field">
          <label htmlFor="agent-task-folder">{t('board.form.project')}</label>
          <div className="board-folder">
            <input
              id="agent-task-folder"
              dir="ltr"
              list="agent-task-projects"
              value={directory}
              onChange={(e) => setDirectory(e.target.value)}
            />
            <datalist id="agent-task-projects">
              {projects.map((p) => (
                <option key={p.id} value={p.directory}>
                  {p.name}
                </option>
              ))}
            </datalist>
            <button
              type="button"
              className="button button-secondary"
              onClick={() => void browse()}
            >
              <FolderOpen size={15} />
              {t('board.form.choose')}
            </button>
          </div>
          {ready ? (
            <small>
              {t('board.form.startsFrom', {
                branch: `\u2068${ready.branch}\u2069`,
              })}
            </small>
          ) : null}
          {ready && ready.uncommitted > 0 ? (
            <small className="board-warning">
              {t('board.form.uncommitted', { count: ready.uncommitted })}
            </small>
          ) : null}
        </div>
        <fieldset>
          <legend>{t('board.form.agents')}</legend>
          <div className="board-choices">
            {(['claude', 'codex'] as const).map((agent) => (
              <label key={agent} className="board-choice">
                <input
                  type="checkbox"
                  checked={agents.includes(agent)}
                  onChange={() => toggle(agent)}
                />
                {AGENT_NAMES[agent]}
              </label>
            ))}
          </div>
          {agents.length === 2 ? (
            <small className="board-hint">{t('board.form.both')}</small>
          ) : null}
        </fieldset>
        {ready && asksEnv ? (
          <fieldset>
            <legend>
              {t('board.form.env', {
                files: `\u2066${ready.envFiles.join(', ')}\u2069`,
              })}
            </legend>
            <div className="board-choices">
              {([true, false] as const).map((copy) => (
                <label key={String(copy)} className="board-choice">
                  <input
                    type="radio"
                    name="agent-task-env"
                    checked={copyEnv === copy}
                    onChange={() => setCopyEnv(copy)}
                  />
                  {t(copy ? 'board.form.envYes' : 'board.form.envNo')}
                </label>
              ))}
            </div>
            <small className="board-hint">{t('board.form.envNote')}</small>
          </fieldset>
        ) : null}
        {error ? (
          <p className="field-error" role="alert">
            {error}
          </p>
        ) : null}
        <footer className="form-footer">
          <button
            type="button"
            className="button button-quiet"
            onClick={onClose}
          >
            {t('board.reviewPanel.cancel')}
          </button>
          <button
            type="submit"
            className="button button-primary"
            disabled={!complete || starting}
          >
            {starting ? <LoaderCircle size={15} className="spin" /> : null}
            {t(starting ? 'board.form.starting' : 'board.form.start')}
          </button>
        </footer>
      </form>
    </Modal>
  );
}
