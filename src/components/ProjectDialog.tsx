import { useEffect, useState } from 'react';
import { open } from '@tauri-apps/plugin-dialog';
import { Check, FileText, FolderOpen, LoaderCircle, Plus } from 'lucide-react';
import type { FormEvent } from 'react';
import { api, desktop, errorMessage } from '../api';
import { loadsProfile, shellChoices, shellPrompt } from '../types';
import type { CommandSuggestion, Project, Restart, Shell } from '../types';
import { workspace, useWorkspace } from '../workspace';
import { Modal, ShellIcon, Switch } from './ui';
import { t } from '../i18n';
import {
  EnvironmentRow,
  mergeImported,
  EnvImportPanel,
} from './ProjectEnvEditor';
import type { EnvRow, EnvImport } from './ProjectEnvEditor';

export function ProjectDialog({
  project,
  onClose,
}: {
  project: Project | null;
  onClose: () => void;
}) {
  const { shells, settings } = useWorkspace();
  const [name, setName] = useState(project?.name ?? '');
  const [directory, setDirectory] = useState(project?.directory ?? '');
  const [command, setCommand] = useState(project?.command ?? '');
  const [shell, setShell] = useState<Shell>(project?.shell ?? 'powershell');
  const [restart, setRestart] = useState<Restart>(project?.restart ?? 'never');
  const [loadProfile, setLoadProfile] = useState(project?.loadProfile ?? false);
  const [alertOnCrash, setAlertOnCrash] = useState(
    project?.alertOnCrash ?? true,
  );
  const [alertCpu, setAlertCpu] = useState(
    project?.alertCpuPercent?.toString() ?? '',
  );
  const [alertMemory, setAlertMemory] = useState(
    project?.alertMemoryMb?.toString() ?? '',
  );
  const [env, setEnv] = useState<EnvRow[]>(
    (project?.env ?? []).map((variable) => ({
      ...variable,
      key: crypto.randomUUID(),
      replacing: false,
    })),
  );
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [suggestions, setSuggestions] = useState<CommandSuggestion[]>([]);
  const [importer, setImporter] = useState<EnvImport | null>(null);
  // Suggestions follow the folder, whether it was picked or typed.
  useEffect(() => {
    setSuggestions([]);
    const folder = directory.trim();
    if (!desktop || !/^[a-zA-Z]:[\\/]/.test(folder)) return;
    let current = true;
    const timer = setTimeout(() => {
      api
        .detectProjectCommands(folder)
        .then((found) => current && setSuggestions(found))
        .catch(() => undefined);
    }, 300);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [directory]);
  const changeRow = (key: string, patch: Partial<EnvRow>) =>
    setEnv((rows) =>
      rows.map((row) => (row.key === key ? { ...row, ...patch } : row)),
    );
  async function browse() {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: t('projects.form.chooseDirectory'),
      });
      if (typeof selected === 'string') {
        setDirectory(selected);
        if (!name.trim())
          setName(selected.split(/[\\/]/).filter(Boolean).pop() ?? '');
      }
    } catch (e) {
      setError(errorMessage(e));
    }
  }
  async function submit(event: FormEvent) {
    event.preventDefault();
    // An empty value would reach the program as no variable at all.
    const empty = env.find(
      (row) => row.name.trim() && !row.secret && !(row.value ?? ''),
    );
    if (empty) {
      setError(t('projects.form.emptyVariable', { name: empty.name.trim() }));
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await workspace.saveProject({
        id: project?.id ?? crypto.randomUUID(),
        name: name.trim(),
        directory: directory.trim(),
        command: command.trim(),
        shell,
        restart,
        // Blank rows are ones the user added and left. A stored secret goes with
        // no value, which keeps it.
        env: env
          .filter((row) => row.name.trim())
          .map(({ name, value, secret }) => ({
            name: name.trim(),
            value: secret && !value ? undefined : (value ?? ''),
            secret,
            isSet: false,
          })),
        loadProfile: loadsProfile(shell) && loadProfile,
        alertOnCrash,
        alertCpuPercent: alertCpu.trim() ? Number(alertCpu) : null,
        alertMemoryMb: alertMemory.trim() ? Number(alertMemory) : null,
      });
      onClose();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setSaving(false);
    }
  }
  return (
    <Modal
      title={
        project ? t('projects.form.editTitle') : t('projects.form.addTitle')
      }
      subtitle={t('projects.form.subtitle')}
      onClose={() => {
        if (!saving) onClose();
      }}
    >
      <form onSubmit={(event) => void submit(event)} className="project-form">
        <div className="form-field">
          <label htmlFor="project-name">{t('projects.form.name')}</label>
          <input
            id="project-name"
            autoFocus
            required
            maxLength={100}
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder="OLUZA NetDoctor"
            disabled={saving}
          />
        </div>
        <div className="form-field">
          <label htmlFor="project-directory">
            {t('projects.form.directory')}
          </label>
          <div className="input-with-button">
            <input
              id="project-directory"
              required
              value={directory}
              onChange={(event) => setDirectory(event.target.value)}
              placeholder="C:\projects\my-project"
              disabled={saving}
              className="mono"
              dir="ltr"
            />
            <button
              className="button button-secondary"
              type="button"
              disabled={saving || !desktop}
              onClick={() => void browse()}
            >
              <FolderOpen size={15} />
              {t('common.browse')}
            </button>
          </div>
        </div>
        <div className="form-field">
          <label htmlFor="project-command">{t('projects.form.command')}</label>
          <div className="command-input" dir="ltr">
            <span aria-hidden="true">{shellPrompt(shell)}</span>
            <textarea
              id="project-command"
              aria-describedby="command-help"
              required
              maxLength={8191}
              rows={2}
              value={command}
              onChange={(event) => setCommand(event.target.value)}
              placeholder="npm run dev"
              disabled={saving}
            />
          </div>
          <small id="command-help">{t('projects.form.commandHelp')}</small>
          {suggestions.length ? (
            <div
              className="chip-row"
              role="group"
              aria-label={t('projects.form.suggested')}
            >
              {suggestions.map((item) => (
                <button
                  type="button"
                  key={item.command}
                  className="chip"
                  dir="ltr"
                  disabled={saving}
                  onClick={() => {
                    setCommand(item.command);
                    if (!name.trim()) setName(item.name);
                  }}
                >
                  {item.label}
                </button>
              ))}
            </div>
          ) : null}
        </div>
        <fieldset>
          <legend>{t('newSession.shell')}</legend>
          <div className="segmented">
            {shellChoices(
              shells,
              project?.shell,
              settings.showToolWslDistributions,
            ).map((item) => (
              <button
                type="button"
                key={item.id}
                className={shell === item.id ? 'selected' : ''}
                disabled={saving || !item.available}
                onClick={() => setShell(item.id)}
                aria-pressed={shell === item.id}
              >
                <ShellIcon small shell={item.id} />
                {item.label}
                {item.available ? null : (
                  <small>{t('newSession.notInstalled')}</small>
                )}
                {shell === item.id ? <Check size={14} /> : null}
              </button>
            ))}
          </div>
        </fieldset>
        <fieldset>
          <legend>{t('projects.form.restart')}</legend>
          <div className="segmented">
            {(
              [
                ['never', t('projects.form.restartNever')],
                ['on-failure', t('projects.form.restartOnFailure')],
              ] as [Restart, string][]
            ).map(([value, label]) => (
              <button
                type="button"
                key={value}
                className={restart === value ? 'selected' : ''}
                disabled={saving}
                onClick={() => setRestart(value)}
                aria-pressed={restart === value}
              >
                {label}
                {restart === value ? <Check size={14} /> : null}
              </button>
            ))}
          </div>
          <small>
            {restart === 'on-failure'
              ? t('projects.form.restartOnFailureNote')
              : t('projects.form.restartNeverNote')}
          </small>
        </fieldset>
        {loadsProfile(shell) ? (
          <fieldset>
            <legend>{t('projects.form.profile')}</legend>
            <div className="switch-row">
              <Switch
                label={t('settings.terminal.loadProfile')}
                checked={loadProfile}
                disabled={saving}
                onChange={setLoadProfile}
              />
              <small>
                {loadProfile
                  ? t('projects.form.profileOn')
                  : t('projects.form.profileOff')}
              </small>
            </div>
          </fieldset>
        ) : null}
        <fieldset>
          <legend>{t('projects.form.alerts')}</legend>
          <div className="switch-row">
            <Switch
              label={t('projects.form.alertCrash')}
              checked={alertOnCrash}
              disabled={saving}
              onChange={setAlertOnCrash}
            />
            <small>{t('projects.form.alertCrashNote')}</small>
          </div>
          <div className="form-field">
            <label htmlFor="alert-cpu">{t('projects.form.alertCpu')}</label>
            <input
              id="alert-cpu"
              type="number"
              min={1}
              max={100}
              step={1}
              inputMode="numeric"
              value={alertCpu}
              onChange={(event) => setAlertCpu(event.target.value)}
              placeholder={t('projects.form.off')}
              disabled={saving}
            />
            <small>{t('projects.form.alertCpuNote')}</small>
          </div>
          <div className="form-field">
            <label htmlFor="alert-memory">
              {t('projects.form.alertMemory')}
            </label>
            <input
              id="alert-memory"
              type="number"
              min={1}
              max={65536}
              step={1}
              inputMode="numeric"
              value={alertMemory}
              onChange={(event) => setAlertMemory(event.target.value)}
              placeholder={t('projects.form.off')}
              disabled={saving}
            />
            <small>{t('projects.form.alertMemoryNote')}</small>
          </div>
        </fieldset>
        <fieldset>
          <legend>{t('projects.form.environment')}</legend>
          {env.length ? (
            <div className="env-list">
              {env.map((row) => (
                <EnvironmentRow
                  key={row.key}
                  row={row}
                  disabled={saving}
                  onChange={(patch) => changeRow(row.key, patch)}
                  onRemove={() =>
                    setEnv((rows) => rows.filter((r) => r.key !== row.key))
                  }
                />
              ))}
            </div>
          ) : null}
          <button
            type="button"
            className="button button-secondary env-add"
            disabled={saving || env.length >= 100}
            onClick={() =>
              setEnv((rows) => [
                ...rows,
                {
                  key: crypto.randomUUID(),
                  name: '',
                  value: '',
                  secret: false,
                  isSet: false,
                  replacing: false,
                },
              ])
            }
          >
            <Plus size={14} />
            {t('env.add')}
          </button>
          <button
            type="button"
            className="button button-secondary env-add"
            disabled={saving || env.length >= 100}
            onClick={() => setImporter({ files: null, items: null })}
          >
            <FileText size={14} />
            {t('env.import')}
          </button>
          {importer ? (
            <EnvImportPanel
              directory={directory.trim()}
              state={importer}
              onChange={setImporter}
              onApply={(items) => {
                setEnv((rows) => mergeImported(rows, items));
                setImporter(null);
              }}
            />
          ) : null}
          <small>{t('env.note')}</small>
        </fieldset>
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
            onClick={onClose}
          >
            {t('common.cancel')}
          </button>
          <button
            className="button button-primary"
            type="submit"
            disabled={saving || !desktop}
          >
            {saving ? (
              <LoaderCircle size={15} className="spin" />
            ) : (
              <Plus size={15} />
            )}
            {project ? t('projects.form.save') : t('projects.form.add')}
          </button>
        </div>
      </form>
    </Modal>
  );
}
