import { useState } from 'react';
import type { FormEvent } from 'react';
import { LoaderCircle, Play } from 'lucide-react';
import { errorMessage } from '../api';
import { t } from '../i18n';
import { fillCommand, placeholders } from '../savedCommands';
import type { SavedCommand } from '../types';
import { useWorkspace, workspace } from '../workspace';
import { Modal } from './ui';

/** Names in a sentence of either direction, each kept whole. */
const listed = (names: string[]) =>
  names.map((name) => `\u2068${name}\u2069`).join(t('common.listSeparator'));

/** The form that adds a command or changes one. */
function CommandForm({ initial }: { initial: SavedCommand }) {
  const { projects } = useWorkspace();
  const [name, setName] = useState(initial.name);
  const [command, setCommand] = useState(initial.command);
  const [projectId, setProjectId] = useState(initial.projectId ?? '');
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const asked = placeholders(command).map((p) => p.name);
  const complete = name.trim() !== '' && command.trim() !== '';

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!complete || saving) return;
    setSaving(true);
    setError(null);
    try {
      await workspace.saveCommand({
        id: initial.id,
        name,
        command,
        projectId: projectId || undefined,
      });
      workspace.closeCommandForm();
    } catch (e) {
      setError(errorMessage(e));
      setSaving(false);
    }
  }
  return (
    <Modal
      title={t(
        initial.id ? 'commands.form.editTitle' : 'commands.form.addTitle',
      )}
      onClose={() => {
        if (!saving) workspace.closeCommandForm();
      }}
    >
      <form className="project-form" onSubmit={(e) => void submit(e)}>
        <div className="form-field">
          <label htmlFor="saved-command-name">{t('commands.form.name')}</label>
          <input
            id="saved-command-name"
            dir={name ? 'auto' : undefined}
            maxLength={60}
            placeholder={t('commands.form.nameHint')}
            value={name}
            onChange={(e) => setName(e.target.value)}
          />
        </div>
        <div className="form-field">
          <label htmlFor="saved-command-line">
            {t('commands.form.command')}
          </label>
          <input
            id="saved-command-line"
            className="mono"
            dir="ltr"
            spellCheck={false}
            autoComplete="off"
            placeholder="npm run dev -- --port {port=3000}"
            value={command}
            onChange={(e) => setCommand(e.target.value)}
          />
          <small>
            {asked.length
              ? t('commands.form.asks', { names: listed(asked) })
              : t('commands.form.help')}
          </small>
          <small>{t('commands.form.secrets')}</small>
        </div>
        <div className="form-field">
          <label htmlFor="saved-command-project">
            {t('commands.form.project')}
          </label>
          <select
            id="saved-command-project"
            value={projectId}
            onChange={(e) => setProjectId(e.target.value)}
          >
            <option value="">{t('commands.form.anywhere')}</option>
            {projects.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
          <small>
            {t(
              projectId
                ? 'commands.form.projectNote'
                : 'commands.form.anywhereNote',
            )}
          </small>
        </div>
        {error ? (
          <div className="inline-error" role="alert">
            {error}
          </div>
        ) : null}
        <div className="form-footer">
          <button
            type="button"
            className="button button-secondary"
            disabled={saving}
            onClick={workspace.closeCommandForm}
          >
            {t('common.cancel')}
          </button>
          <button
            type="submit"
            className="button button-primary"
            disabled={!complete || saving}
          >
            {saving ? <LoaderCircle size={14} className="spin" /> : null}
            {t('commands.form.save')}
          </button>
        </div>
      </form>
    </Modal>
  );
}

/** Asks for the values of a command's placeholders and shows what will run. */
function CommandValues({ command }: { command: SavedCommand }) {
  const asked = placeholders(command.command);
  const [values, setValues] = useState<Record<string, string>>(() =>
    Object.fromEntries(asked.map((p) => [p.name, p.value])),
  );
  const complete = asked.every((p) => values[p.name].trim() !== '');
  function submit(event: FormEvent) {
    event.preventDefault();
    if (!complete) return;
    // Closed first, so that focus goes back before the terminal takes it.
    workspace.closeCommandValues();
    void workspace.runCommandWith(command, values);
  }
  return (
    <Modal
      title={command.name}
      subtitle={t('commands.values.subtitle')}
      onClose={workspace.closeCommandValues}
    >
      <form className="project-form" onSubmit={submit}>
        {asked.map((p, index) => (
          <div className="form-field" key={p.name}>
            <label htmlFor={`command-value-${index}`}>
              <bdi>{p.name}</bdi>
            </label>
            <input
              id={`command-value-${index}`}
              className="mono"
              dir="ltr"
              spellCheck={false}
              autoComplete="off"
              value={values[p.name]}
              onChange={(e) =>
                setValues((all) => ({ ...all, [p.name]: e.target.value }))
              }
            />
          </div>
        ))}
        <div className="form-field">
          <small>{t('commands.values.preview')}</small>
          <code className="command-preview" dir="ltr">
            {fillCommand(
              command.command,
              // An empty value still shows as its placeholder.
              Object.fromEntries(
                Object.entries(values).filter(([, v]) => v.trim() !== ''),
              ),
            )}
          </code>
        </div>
        <div className="form-footer">
          <button
            type="button"
            className="button button-secondary"
            onClick={workspace.closeCommandValues}
          >
            {t('common.cancel')}
          </button>
          <button
            type="submit"
            className="button button-primary"
            disabled={!complete}
          >
            <Play size={12} fill="currentColor" />
            {t('commands.values.run')}
          </button>
        </div>
      </form>
    </Modal>
  );
}

/** The saved commands' dialogs. They open from any page and the palette. */
export default function CommandDialogs() {
  const { commandForm, commandValues } = useWorkspace();
  return (
    <>
      {commandForm ? <CommandForm initial={commandForm} /> : null}
      {commandValues ? (
        <CommandValues key={commandValues.id} command={commandValues} />
      ) : null}
    </>
  );
}
