import { useEffect, useState } from 'react';
import type { FormEvent } from 'react';
import { open } from '@tauri-apps/plugin-dialog';
import {
  Activity,
  Copy,
  FileDown,
  FolderOpen,
  KeyRound,
  LoaderCircle,
  Pencil,
  Plug,
  Plus,
  Server,
  Trash2,
  Upload,
  X,
} from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import { GROUP_TINTS } from '../groups';
import { MAX_FORWARDS, hostProblems, importable } from '../hosts';
import type { ForwardRow } from '../hosts';
import type { HostField } from '../hosts';
import type { Host, ImportedHost } from '../types';
import { useWorkspace, workspace } from '../workspace';
import { t } from '../i18n';
import { IconButton, Modal } from './ui';
import HostFiles from './HostFiles';
import ServerPage from './ServerPage';

/** `user@host:port`; hostnames, users and ports always read left to right. */
export const hostAddress = (host: Host) =>
  `${host.user}@${host.host}:${host.port}`;

function Swatches({
  value,
  onChange,
  disabled,
}: {
  value: number | undefined;
  onChange: (value: number | undefined) => void;
  disabled?: boolean;
}) {
  return (
    <div className="swatches" role="group" aria-label={t('hosts.form.color')}>
      <button
        type="button"
        className={`swatch swatch-none ${value === undefined ? 'chosen' : ''}`}
        aria-pressed={value === undefined}
        aria-label={t('hosts.form.noColor')}
        title={t('hosts.form.noColor')}
        disabled={disabled}
        onClick={() => onChange(undefined)}
      >
        <X size={12} />
      </button>
      {Array.from({ length: GROUP_TINTS }, (_, tint) => (
        <button
          type="button"
          key={tint}
          data-tint={tint}
          className={`swatch ${value === tint ? 'chosen' : ''}`}
          aria-pressed={value === tint}
          aria-label={t('hosts.form.colorN', { n: tint + 1 })}
          title={t('hosts.form.colorN', { n: tint + 1 })}
          disabled={disabled}
          onClick={() => onChange(tint)}
        />
      ))}
    </div>
  );
}

function HostDialog({
  host,
  onClose,
}: {
  host: Host | null;
  onClose: () => void;
}) {
  const [name, setName] = useState(host?.name ?? '');
  const [user, setUser] = useState(host?.user ?? '');
  const [address, setAddress] = useState(host?.host ?? '');
  const [port, setPort] = useState(String(host?.port ?? 22));
  const [identity, setIdentity] = useState(host?.identityFile ?? '');
  const [tmuxOn, setTmuxOn] = useState(Boolean(host?.tmux));
  const [tmuxName, setTmuxName] = useState(host?.tmux ?? 'oluza');
  const [forwards, setForwards] = useState<ForwardRow[]>(
    (host?.forwards ?? []).map((f) => ({
      local: String(f.localPort),
      remoteHost: f.remoteHost,
      remote: String(f.remotePort),
    })),
  );
  const setForward = (i: number, patch: Partial<ForwardRow>) =>
    setForwards((rows) =>
      rows.map((row, j) => (j === i ? { ...row, ...patch } : row)),
    );
  const [jump, setJump] = useState(host?.jumpHost ?? '');
  const [color, setColor] = useState<number | undefined>(host?.groupColor);
  const [touched, setTouched] = useState<Partial<Record<HostField, boolean>>>(
    {},
  );
  const [submitted, setSubmitted] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [publicKey, setPublicKey] = useState<string | null>(null);

  const problems = hostProblems({
    name,
    host: address,
    port,
    user,
    identity,
    jump,
    tmux: tmuxOn ? tmuxName : null,
    forwards,
  });
  const shown = (field: HostField) =>
    submitted || touched[field] ? problems[field] : undefined;
  const touch = (field: HostField) =>
    setTouched((current) => ({ ...current, [field]: true }));
  const identityProblem = problems.identity;

  // The Copy button appears only when a matching .pub file can be read.
  useEffect(() => {
    const file = identity.trim();
    setPublicKey(null);
    if (!file || identityProblem || !desktop) return;
    let current = true;
    api
      .hostPublicKey(file)
      .then((key) => {
        if (current) setPublicKey(key);
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [identity, identityProblem]);

  async function choose() {
    try {
      const selected = await open({
        multiple: false,
        title: t('hosts.form.chooseIdentity'),
      });
      if (typeof selected === 'string') setIdentity(selected);
    } catch (e) {
      setError(errorMessage(e));
    }
  }
  async function copyKey() {
    if (!publicKey) return;
    try {
      await navigator.clipboard.writeText(publicKey);
      workspace.notify(t('hosts.form.keyCopied'));
    } catch {
      workspace.notify(t('terminal.clipboardFailed'), true);
    }
  }
  async function submit(event: FormEvent) {
    event.preventDefault();
    setSubmitted(true);
    setError(null);
    if (Object.keys(problems).length) return;
    setSaving(true);
    try {
      await workspace.saveHost(
        {
          name: name.trim(),
          host: address.trim(),
          port: Number(port),
          user: user.trim(),
          identityFile: identity.trim() || undefined,
          jumpHost: jump.trim() || undefined,
          groupColor: color,
          tmux: tmuxOn ? tmuxName.trim() : undefined,
          forwards: forwards.map((row) => ({
            localPort: Number(row.local.trim()),
            remoteHost: row.remoteHost.trim(),
            remotePort: Number(row.remote.trim()),
          })),
        },
        host?.id,
      );
      workspace.notify(t('hosts.saved'));
      onClose();
    } catch (e) {
      setError(errorMessage(e));
      setSaving(false);
    }
  }
  const field = (
    key: HostField,
    label: string,
    value: string,
    set: (value: string) => void,
    options: { placeholder?: string; ltr?: boolean; note?: string } = {},
  ) => {
    const problem = shown(key);
    const id = `host-${key}`;
    return (
      <div className={`form-field ${problem ? 'has-error' : ''}`}>
        <label htmlFor={id}>{label}</label>
        <input
          id={id}
          value={value}
          dir={options.ltr ? 'ltr' : undefined}
          placeholder={options.placeholder}
          disabled={saving}
          aria-invalid={problem ? true : undefined}
          aria-describedby={problem ? `${id}-error` : undefined}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => set(e.target.value)}
          onBlur={() => touch(key)}
        />
        {problem ? (
          <small className="field-error" id={`${id}-error`} role="alert">
            {t(`hosts.errors.${key}`)}
          </small>
        ) : options.note ? (
          <small>{options.note}</small>
        ) : null}
      </div>
    );
  };
  return (
    <Modal
      title={host ? t('hosts.form.editTitle') : t('hosts.form.addTitle')}
      subtitle={t('hosts.form.subtitle')}
      onClose={() => {
        if (!saving) onClose();
      }}
    >
      <form className="form-body" onSubmit={(e) => void submit(e)} noValidate>
        {field('name', t('hosts.form.name'), name, setName, {
          placeholder: t('hosts.form.namePlaceholder'),
        })}
        {field('user', t('hosts.form.user'), user, setUser, {
          placeholder: 'deploy',
          ltr: true,
        })}
        {field('host', t('hosts.form.host'), address, setAddress, {
          placeholder: 'server.example.com',
          ltr: true,
        })}
        {field('port', t('hosts.form.port'), port, setPort, { ltr: true })}
        <div className={`form-field ${shown('identity') ? 'has-error' : ''}`}>
          <label htmlFor="host-identity">{t('hosts.form.identity')}</label>
          <div className="input-row">
            <input
              id="host-identity"
              dir="ltr"
              value={identity}
              placeholder={t('hosts.form.identityPlaceholder')}
              disabled={saving}
              spellCheck={false}
              aria-invalid={shown('identity') ? true : undefined}
              onChange={(e) => setIdentity(e.target.value)}
              onBlur={() => touch('identity')}
            />
            <button
              type="button"
              className="button button-secondary"
              disabled={saving || !desktop}
              onClick={() => void choose()}
            >
              <KeyRound size={14} />
              {t('common.browse')}
            </button>
            {publicKey ? (
              <button
                type="button"
                className="button button-secondary"
                onClick={() => void copyKey()}
              >
                <Copy size={14} />
                {t('hosts.form.copyKey')}
              </button>
            ) : null}
          </div>
          {shown('identity') ? (
            <small className="field-error" role="alert">
              {t('hosts.errors.identity')}
            </small>
          ) : (
            <small>{t('hosts.form.identityNote')}</small>
          )}
        </div>
        {field('jump', t('hosts.form.jump'), jump, setJump, {
          placeholder: 'user@gateway:22',
          ltr: true,
          note: t('hosts.form.jumpNote'),
        })}
        <fieldset className="host-session">
          <legend>{t('hosts.form.session')}</legend>
          <label className="check-row">
            <input
              type="checkbox"
              checked={tmuxOn}
              disabled={saving}
              onChange={(e) => setTmuxOn(e.target.checked)}
            />
            <span>{t('hosts.form.tmux')}</span>
          </label>
          {tmuxOn ? (
            <label className="field">
              <span>{t('hosts.form.tmuxName')}</span>
              <input
                value={tmuxName}
                dir="ltr"
                spellCheck={false}
                disabled={saving}
                aria-invalid={problems.tmux ? true : undefined}
                onChange={(e) => setTmuxName(e.target.value)}
              />
            </label>
          ) : null}
          <small>
            {problems.tmux && (submitted || tmuxOn)
              ? t('hosts.errors.tmux')
              : t('hosts.form.tmuxNote')}
          </small>
        </fieldset>
        <fieldset className="host-forwards">
          <legend>{t('hosts.form.forwards')}</legend>
          {forwards.map((row, i) => (
            <div className="forward-row" key={i} dir="ltr">
              <span>127.0.0.1:</span>
              <input
                aria-label={t('hosts.form.localPort')}
                inputMode="numeric"
                value={row.local}
                placeholder="5432"
                disabled={saving}
                onChange={(e) => setForward(i, { local: e.target.value })}
              />
              <span>→</span>
              <input
                aria-label={t('hosts.form.remoteHost')}
                value={row.remoteHost}
                placeholder="localhost"
                spellCheck={false}
                disabled={saving}
                onChange={(e) => setForward(i, { remoteHost: e.target.value })}
              />
              <span>:</span>
              <input
                aria-label={t('hosts.form.remotePort')}
                inputMode="numeric"
                value={row.remote}
                placeholder="5432"
                disabled={saving}
                onChange={(e) => setForward(i, { remote: e.target.value })}
              />
              <IconButton
                label={t('hosts.form.removeForward')}
                disabled={saving}
                onClick={() =>
                  setForwards((rows) => rows.filter((_, j) => j !== i))
                }
              >
                <X size={14} />
              </IconButton>
            </div>
          ))}
          <button
            type="button"
            className="button button-quiet"
            disabled={saving || forwards.length >= MAX_FORWARDS}
            onClick={() =>
              setForwards((rows) => [
                ...rows,
                { local: '', remoteHost: 'localhost', remote: '' },
              ])
            }
          >
            <Plus size={14} />
            {t('hosts.form.addForward')}
          </button>
          <small>
            {problems.forwards && submitted
              ? t('hosts.errors.forwards')
              : t('hosts.form.forwardsNote')}
          </small>
        </fieldset>
        <fieldset>
          <legend>{t('hosts.form.color')}</legend>
          <Swatches value={color} onChange={setColor} disabled={saving} />
        </fieldset>
        <small>{t('hosts.form.passwordNote')}</small>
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
            type="submit"
            className="button button-primary"
            disabled={saving}
          >
            {saving ? <LoaderCircle size={14} className="spin" /> : null}
            {host ? t('hosts.form.save') : t('hosts.form.add')}
          </button>
        </div>
      </form>
    </Modal>
  );
}

function ImportDialog({ onClose }: { onClose: () => void }) {
  const [entries, setEntries] = useState<ImportedHost[] | null>(null);
  const [notes, setNotes] = useState<string[]>([]);
  const [ticked, setTicked] = useState<Set<number>>(new Set());
  const [error, setError] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);

  useEffect(() => {
    let current = true;
    api
      .importSshConfig()
      .then((found) => {
        if (!current) return;
        setEntries(found.hosts);
        setNotes(found.notes);
        // Only entries without a problem start ticked.
        setTicked(
          new Set(
            found.hosts.flatMap((entry, index) =>
              entry.problem ? [] : [index],
            ),
          ),
        );
      })
      .catch((e) => {
        if (current) setError(errorMessage(e));
      });
    return () => {
      current = false;
    };
  }, []);

  // An entry with a problem can't be ticked and is never sent.
  const chosen = importable(
    (entries ?? []).filter((_, index) => ticked.has(index)),
  );
  async function add() {
    setAdding(true);
    setError(null);
    try {
      await workspace.addImportedHosts(chosen);
      onClose();
    } catch (e) {
      setError(errorMessage(e));
      setAdding(false);
    }
  }
  return (
    <Modal
      title={t('hosts.import.title')}
      subtitle={t('hosts.import.subtitle')}
      onClose={() => {
        if (!adding) onClose();
      }}
      wide
    >
      <div className="form-body">
        {entries === null && !error ? (
          <p className="import-loading">
            <LoaderCircle size={14} className="spin" />{' '}
            {t('hosts.import.reading')}
          </p>
        ) : null}
        {entries && !entries.length ? <p>{t('hosts.import.none')}</p> : null}
        {entries?.length ? (
          <ul className="import-list">
            {entries.map((entry, index) => (
              <li
                key={`${entry.alias}-${index}`}
                className={entry.problem ? 'has-problem' : undefined}
              >
                <label>
                  <input
                    type="checkbox"
                    checked={ticked.has(index) && !entry.problem}
                    disabled={Boolean(entry.problem) || adding}
                    onChange={(e) =>
                      setTicked((current) => {
                        const next = new Set(current);
                        if (e.target.checked) next.add(index);
                        else next.delete(index);
                        return next;
                      })
                    }
                  />
                  <span>
                    <strong dir="ltr">{entry.alias}</strong>
                    <small dir="ltr">
                      {`${entry.user ? `${entry.user}@` : ''}${entry.hostName}:${entry.port ?? 22}`}
                      {entry.proxyJump ? ` ← ${entry.proxyJump}` : ''}
                    </small>
                    {entry.problem ? (
                      <small className="field-error">{entry.problem}</small>
                    ) : null}
                  </span>
                </label>
              </li>
            ))}
          </ul>
        ) : null}
        {notes.map((note) => (
          <p className="page-note" key={note}>
            {note}
          </p>
        ))}
        {error ? (
          <div className="inline-error" role="alert">
            {error}
          </div>
        ) : null}
        <div className="form-footer">
          <button
            type="button"
            className="button button-secondary"
            disabled={adding}
            onClick={onClose}
          >
            {t('common.cancel')}
          </button>
          <button
            type="button"
            className="button button-primary"
            disabled={adding || !chosen.length}
            onClick={() => void add()}
          >
            {adding ? <LoaderCircle size={14} className="spin" /> : null}
            {t('hosts.import.add', { count: chosen.length })}
          </button>
        </div>
      </div>
    </Modal>
  );
}

/** A key for a host: make a new pair in ~/.ssh and use it, then put its
 * public half on the server from a terminal (ssh asks for the password once). */
function KeySetup({ host, onClose }: { host: Host; onClose: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  async function create() {
    setBusy(true);
    setError(null);
    try {
      const file = await api.sshGenerateKey(host.id);
      await workspace.saveHost(
        {
          name: host.name,
          host: host.host,
          port: host.port,
          user: host.user,
          identityFile: file,
          jumpHost: host.jumpHost,
          groupColor: host.groupColor,
          tmux: host.tmux,
          forwards: host.forwards,
        },
        host.id,
      );
      workspace.notify(t('hosts.keys.created'));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  async function install() {
    if (!host.identityFile) return;
    setBusy(true);
    setError(null);
    try {
      const line = await api.sshInstallKeyCommand(
        host.id,
        `${host.identityFile}.pub`,
      );
      await navigator.clipboard.writeText(line);
      onClose();
      workspace.navigate('terminal');
      await workspace.createSession('powershell');
      workspace.notify(t('hosts.keys.installCopied'));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Modal
      title={t('hosts.keys.title', { name: host.name })}
      subtitle={t('hosts.keys.note')}
      onClose={onClose}
    >
      <div className="key-setup">
        <section>
          <h3>{t('hosts.keys.createTitle')}</h3>
          <p>{t('hosts.keys.createNote')}</p>
          <button
            type="button"
            className="button button-secondary"
            disabled={busy || !desktop}
            onClick={() => void create()}
          >
            <KeyRound size={14} />
            {t('hosts.keys.create')}
          </button>
        </section>
        <section>
          <h3>{t('hosts.keys.installTitle')}</h3>
          <p>
            {host.identityFile ? (
              <bdi dir="ltr">{host.identityFile}.pub</bdi>
            ) : (
              t('hosts.keys.noKey')
            )}
          </p>
          <button
            type="button"
            className="button button-primary"
            disabled={busy || !desktop || !host.identityFile}
            onClick={() => void install()}
          >
            <Upload size={14} />
            {t('hosts.keys.install')}
          </button>
        </section>
        {error ? (
          <div className="inline-error" role="alert">
            {error}
          </div>
        ) : null}
      </div>
    </Modal>
  );
}

export default function HostsPage() {
  const { hosts, sshMissing, creating } = useWorkspace();
  const [dialog, setDialog] = useState<Host | 'new' | null>(null);
  const [keys, setKeys] = useState<Host | null>(null);
  const [managed, setManaged] = useState<string | null>(null);
  const [files, setFiles] = useState<Host | null>(null);
  const [importing, setImporting] = useState(false);
  const [remove, setRemove] = useState<Host | null>(null);
  const [removing, setRemoving] = useState(false);

  async function confirmRemove() {
    if (!remove) return;
    setRemoving(true);
    try {
      await workspace.removeHost(remove.id);
      setRemove(null);
    } catch (e) {
      workspace.notify(errorMessage(e), true);
    } finally {
      setRemoving(false);
    }
  }
  const actions = (
    <div className="page-actions">
      <button
        className="button button-secondary"
        disabled={!desktop}
        onClick={() => setImporting(true)}
      >
        <FileDown size={16} />
        {t('hosts.importButton')}
      </button>
      <button
        className="button button-primary"
        onClick={() => setDialog('new')}
      >
        <Plus size={16} />
        {t('hosts.add')}
      </button>
    </div>
  );
  const keySetup = keys ? (
    <KeySetup
      host={hosts.find((h) => h.id === keys.id) ?? keys}
      onClose={() => setKeys(null)}
    />
  ) : null;
  const server = hosts.find((h) => h.id === managed);
  if (server)
    return (
      <div className="page-scroll">
        <div className="page-container">
          <ServerPage
            key={server.id}
            host={server}
            onBack={() => setManaged(null)}
            onKeys={() => setKeys(server)}
          />
          {keySetup}
        </div>
      </div>
    );
  return (
    <div className="page-scroll">
      <div className="page-container">
        <header className="page-head">
          <div className="page-title">
            <span className="display-count" aria-hidden="true">
              {hosts.length.toString().padStart(2, '0')}
            </span>
            <div>
              <h1>{t('hosts.title')}</h1>
              <p>
                {hosts.length ? t('hosts.summary') : t('hosts.summaryEmpty')}
              </p>
            </div>
          </div>
          {hosts.length ? actions : null}
        </header>
        {sshMissing ? (
          <div className="inline-error" role="alert">
            {t('hosts.sshMissing')}
          </div>
        ) : null}
        {hosts.length ? (
          <div className="host-grid">
            {hosts.map((host) => (
              <article className="project-card host-card" key={host.id}>
                <header className="project-card-head">
                  <div className="host-title">
                    <span
                      className="host-tag"
                      data-tint={host.groupColor}
                      aria-hidden="true"
                    >
                      <Server size={15} />
                    </span>
                    <div>
                      <h3>{host.name}</h3>
                      <div className="project-path" dir="ltr">
                        <bdi>{hostAddress(host)}</bdi>
                      </div>
                    </div>
                  </div>
                </header>
                {host.jumpHost ? (
                  <p className="host-jump">
                    {t('hosts.via')} <bdi dir="ltr">{host.jumpHost}</bdi>
                  </p>
                ) : null}
                <footer className="host-actions">
                  <button
                    className="button button-primary"
                    disabled={creating || !desktop}
                    onClick={() => {
                      workspace.navigate('terminal');
                      void workspace.connectHost(host.id);
                    }}
                  >
                    <Plug size={14} />
                    {t('hosts.connect')}
                  </button>
                  <button
                    className="button button-secondary host-manage"
                    disabled={!desktop}
                    onClick={() => setManaged(host.id)}
                  >
                    <Activity size={14} />
                    {t('hosts.manage')}
                  </button>
                  <IconButton
                    label={t('hosts.files.title', { name: host.name })}
                    disabled={!desktop}
                    onClick={() => setFiles(host)}
                  >
                    <FolderOpen size={15} />
                  </IconButton>
                  <IconButton
                    label={t('hosts.keys.title', { name: host.name })}
                    onClick={() => setKeys(host)}
                  >
                    <KeyRound size={15} />
                  </IconButton>
                  <IconButton
                    label={t('hosts.edit', { name: host.name })}
                    onClick={() => setDialog(host)}
                  >
                    <Pencil size={15} />
                  </IconButton>
                  <IconButton
                    label={t('hosts.remove', { name: host.name })}
                    onClick={() => setRemove(host)}
                  >
                    <Trash2 size={15} />
                  </IconButton>
                </footer>
              </article>
            ))}
          </div>
        ) : (
          <div className="empty-state">
            <Server size={28} />
            <h2>{t('hosts.emptyTitle')}</h2>
            <p>{t('hosts.emptyBody')}</p>
            {actions}
          </div>
        )}
        {dialog ? (
          <HostDialog
            host={dialog === 'new' ? null : dialog}
            onClose={() => setDialog(null)}
          />
        ) : null}
        {importing ? (
          <ImportDialog onClose={() => setImporting(false)} />
        ) : null}
        {files ? (
          <HostFiles host={files} onClose={() => setFiles(null)} />
        ) : null}
        {keySetup}
        {remove ? (
          <Modal
            title={t('hosts.removeTitle')}
            subtitle={t('hosts.removeSubtitle', { name: remove.name })}
            onClose={() => {
              if (!removing) setRemove(null);
            }}
          >
            <div className="confirm-body">
              <p>{t('hosts.removeBody')}</p>
            </div>
            <div className="form-footer">
              <button
                className="button button-secondary"
                disabled={removing}
                onClick={() => setRemove(null)}
              >
                {t('common.cancel')}
              </button>
              <button
                className="button button-danger"
                disabled={removing}
                onClick={() => void confirmRemove()}
              >
                {removing ? (
                  <LoaderCircle size={14} className="spin" />
                ) : (
                  <Trash2 size={14} />
                )}
                {t('hosts.removeConfirm')}
              </button>
            </div>
          </Modal>
        ) : null}
      </div>
    </div>
  );
}
