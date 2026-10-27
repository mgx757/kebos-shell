import { useState } from 'react';
import { open } from '@tauri-apps/plugin-dialog';
import {
  Check,
  Copy,
  Cpu,
  FileText,
  FolderOpen,
  HardDrive,
  LoaderCircle,
  MemoryStick,
  Pencil,
  Play,
  Plus,
  RotateCw,
  Search,
  Square,
  Trash2,
  X,
} from 'lucide-react';
import type { FormEvent } from 'react';
import { desktop } from '../api';
import { formatMemory, shellLabel } from '../types';
import type { Project, Session, Shell } from '../types';
import { workspace, useWorkspace } from '../workspace';
import { Badge, IconButton, Modal, ShellIcon, StripeMeter } from './ui';
import TerminalView from './TerminalView';

function ProjectDialog({
  project,
  onClose,
}: {
  project: Project | null;
  onClose: () => void;
}) {
  const [name, setName] = useState(project?.name ?? '');
  const [directory, setDirectory] = useState(project?.directory ?? '');
  const [command, setCommand] = useState(project?.command ?? '');
  const [shell, setShell] = useState<Shell>(project?.shell ?? 'powershell');
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  async function browse() {
    try {
      const selected = await open({
        directory: true,
        multiple: false,
        title: 'Choose project directory',
      });
      if (typeof selected === 'string') {
        setDirectory(selected);
        if (!name.trim())
          setName(selected.split(/[\\/]/).filter(Boolean).pop() ?? '');
      }
    } catch (e) {
      setError(String(e));
    }
  }
  async function submit(event: FormEvent) {
    event.preventDefault();
    setSaving(true);
    setError(null);
    try {
      await workspace.saveProject({
        id: project?.id ?? crypto.randomUUID(),
        name: name.trim(),
        directory: directory.trim(),
        command: command.trim(),
        shell,
      });
      onClose();
    } catch (e) {
      setError(String(e));
    } finally {
      setSaving(false);
    }
  }
  return (
    <Modal
      title={project ? 'Edit project' : 'Add a project'}
      subtitle="Point OLUZA Shell at a folder and the command you use to run it."
      onClose={() => {
        if (!saving) onClose();
      }}
    >
      <form onSubmit={(event) => void submit(event)} className="project-form">
        <div className="form-field">
          <label htmlFor="project-name">Project name</label>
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
          <label htmlFor="project-directory">Project directory</label>
          <div className="input-with-button">
            <input
              id="project-directory"
              required
              value={directory}
              onChange={(event) => setDirectory(event.target.value)}
              placeholder="D:\myprojects2\my-project"
              disabled={saving}
              className="mono"
            />
            <button
              className="button button-secondary"
              type="button"
              disabled={saving || !desktop}
              onClick={() => void browse()}
            >
              <FolderOpen size={15} />
              Browse
            </button>
          </div>
        </div>
        <div className="form-field">
          <label htmlFor="project-command">Launch command</label>
          <div className="command-input">
            <span aria-hidden="true">{shell === 'powershell' ? '>' : '$'}</span>
            <textarea
              id="project-command"
              aria-describedby="command-help"
              required
              maxLength={8192}
              rows={2}
              value={command}
              onChange={(event) => setCommand(event.target.value)}
              placeholder="npm run dev"
              disabled={saving}
            />
          </div>
          <small id="command-help">
            The command you normally run in this project’s folder.
          </small>
        </div>
        <fieldset>
          <legend>Shell</legend>
          <div className="segmented">
            {(['powershell', 'cmd'] as Shell[]).map((value) => (
              <button
                type="button"
                key={value}
                className={shell === value ? 'selected' : ''}
                disabled={saving}
                onClick={() => setShell(value)}
                aria-pressed={shell === value}
              >
                <ShellIcon small cmd={value === 'cmd'} />
                {shellLabel(value)}
                {shell === value ? <Check size={14} /> : null}
              </button>
            ))}
          </div>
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
            Cancel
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
            {project ? 'Save changes' : 'Add project'}
          </button>
        </div>
      </form>
    </Modal>
  );
}

function LogsDialog({
  project,
  session,
  onClose,
}: {
  project: Project;
  session: Session | undefined;
  onClose: () => void;
}) {
  return (
    <Modal
      wide
      title={`${project.name} · Logs`}
      subtitle={project.command}
      onClose={onClose}
    >
      <div className="log-toolbar">
        <span>
          <ShellIcon small cmd={project.shell === 'cmd'} />
          {shellLabel(project.shell)}
        </span>
        {session ? (
          <Badge tone={session.status === 'running' ? 'success' : 'neutral'}>
            <i />
            {session.status === 'running' ? 'Running' : 'Stopped'}
          </Badge>
        ) : (
          <Badge>No runs yet</Badge>
        )}
      </div>
      <div className="logs-container">
        {session ? (
          <TerminalView key={session.id} session={session} shown readOnly />
        ) : (
          <div className="empty-state compact">
            <FileText size={28} />
            <h2>No output yet</h2>
            <p>Start this project and its output appears here live.</p>
            <button
              className="button button-primary"
              disabled={!desktop}
              onClick={() => void workspace.projectAction(project.id, 'start')}
            >
              <Play size={14} />
              Start project
            </button>
          </div>
        )}
      </div>
      <div className="modal-note">
        Select text and press Ctrl+Shift+C to copy. Output is kept for the
        current run.
      </div>
    </Modal>
  );
}

export default function ProjectsPage() {
  const { projects, sessions, resources, busyProjects, info } = useWorkspace();
  const [dialog, setDialog] = useState<Project | 'new' | null>(null);
  const [remove, setRemove] = useState<Project | null>(null);
  const [removing, setRemoving] = useState(false);
  const [logs, setLogs] = useState<Project | null>(null);
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<'all' | 'running' | 'stopped'>('all');
  const projectSessions = new Map(
    sessions.filter((s) => s.projectId).map((s) => [s.projectId, s]),
  );
  const running = projects.filter(
    (p) => projectSessions.get(p.id)?.status === 'running',
  ).length;
  const filtered = projects.filter(
    (p) =>
      `${p.name} ${p.directory}`.toLowerCase().includes(query.toLowerCase()) &&
      (filter === 'all' ||
        (projectSessions.get(p.id)?.status === 'running') ===
          (filter === 'running')),
  );
  const measured = resources.sampledAt > 0;
  const memoryPercent = resources.totalMemory
    ? (resources.usedMemory / resources.totalMemory) * 100
    : 0;
  async function confirmRemove() {
    if (!remove) return;
    setRemoving(true);
    try {
      await workspace.removeProject(remove.id);
      setRemove(null);
    } catch (e) {
      workspace.notify(String(e), true);
    } finally {
      setRemoving(false);
    }
  }
  return (
    <div className="page-scroll">
      <div className="page-container">
        <header className="page-head">
          <div className="page-title">
            <span className="display-count" aria-hidden="true">
              {projects.length.toString().padStart(2, '0')}
            </span>
            <div>
              <h1>Projects</h1>
              <p>
                {projects.length
                  ? `${running} of ${projects.length} running. Start, stop and follow each one from here.`
                  : 'Save a folder and its launch command, then run it with one click.'}
              </p>
            </div>
          </div>
          <button
            className="button button-primary"
            onClick={() => setDialog('new')}
          >
            <Plus size={16} />
            Add project
          </button>
        </header>

        <section className="system-strip" aria-label="System overview">
          <div className="sys-cell">
            <span className="sys-label">
              <Cpu size={14} />
              CPU
            </span>
            <span className="sys-value">
              {measured ? resources.cpu.toFixed(1) : '—'}
              <small>%</small>
            </span>
            <StripeMeter
              value={measured ? resources.cpu : 0}
              segments={44}
              label="CPU usage"
            />
          </div>
          <div className="sys-cell">
            <span className="sys-label">
              <MemoryStick size={14} />
              Memory
            </span>
            <span className="sys-value">
              {measured ? formatMemory(resources.usedMemory) : '—'}
              <small>
                of {measured ? formatMemory(resources.totalMemory) : '—'}
              </small>
            </span>
            <StripeMeter
              value={measured ? memoryPercent : 0}
              segments={44}
              label="Memory usage"
            />
          </div>
          <div className="sys-cell">
            <span className="sys-label">
              <HardDrive size={14} />
              Processes
            </span>
            <span className="sys-value">
              {measured ? resources.processCount : '—'}
            </span>
            <span className="sys-foot">
              {measured ? 'Sampled every 2 seconds' : 'Waiting for the desktop app'}
            </span>
          </div>
        </section>

        <div className="project-toolbar">
          <div className="filter-tabs" role="group" aria-label="Project filters">
            {(['all', 'running', 'stopped'] as const).map((value) => (
              <button
                key={value}
                className={filter === value ? 'active' : ''}
                aria-pressed={filter === value}
                onClick={() => setFilter(value)}
              >
                {value === 'all'
                  ? 'All projects'
                  : value === 'running'
                    ? 'Running'
                    : 'Stopped'}
                <span>
                  {value === 'all'
                    ? projects.length
                    : value === 'running'
                      ? running
                      : projects.length - running}
                </span>
              </button>
            ))}
          </div>
          <div className="search-input">
            <Search size={15} />
            <input
              aria-label="Search projects"
              placeholder="Search by name or folder"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
            {query ? (
              <IconButton label="Clear search" onClick={() => setQuery('')}>
                <X size={13} />
              </IconButton>
            ) : null}
          </div>
        </div>

        {filtered.length ? (
          <div className="project-grid">
            {filtered.map((project) => {
              const session = projectSessions.get(project.id);
              const isRunning = session?.status === 'running';
              const busy = busyProjects.includes(project.id);
              const metric = isRunning
                ? resources.projects.find((p) => p.projectId === project.id)
                : undefined;
              return (
                <article
                  className={`project-card ${isRunning ? 'project-running' : ''}`}
                  key={project.id}
                >
                  <header className="project-card-head">
                    <div>
                      <h3>{project.name}</h3>
                      <div className="project-path" title={project.directory}>
                        {project.directory}
                      </div>
                    </div>
                    <Badge tone={isRunning ? 'success' : 'neutral'}>
                      <i />
                      {isRunning ? 'Running' : 'Stopped'}
                    </Badge>
                  </header>
                  <div className="project-command">
                    <span className="command-prefix">
                      {project.shell === 'powershell' ? '>' : '$'}
                    </span>
                    <code title={project.command}>{project.command}</code>
                    <IconButton
                      label={`Copy ${project.name} launch command`}
                      onClick={() => {
                        navigator.clipboard
                          .writeText(project.command)
                          .then(() =>
                            workspace.notify('Launch command copied.'),
                          )
                          .catch(() =>
                            workspace.notify(
                              'Clipboard access was denied.',
                              true,
                            ),
                          );
                      }}
                    >
                      <Copy size={13} />
                    </IconButton>
                  </div>
                  <dl className="project-facts">
                    <div>
                      <dt>Shell</dt>
                      <dd>{shellLabel(project.shell)}</dd>
                    </div>
                    <div>
                      <dt>{isRunning ? 'Process' : 'Last run'}</dt>
                      <dd>
                        {isRunning
                          ? `PID ${session.pid}${session.containment !== 'job' ? ' · Best-effort cleanup' : ''}`
                          : session?.exitCode != null
                            ? `Exited ${session.exitCode}`
                            : 'Never'}
                      </dd>
                    </div>
                    <div>
                      <dt>CPU</dt>
                      <dd>
                        {isRunning
                          ? metric
                            ? `${metric.cpu.toFixed(1)}%`
                            : 'Sampling…'
                          : '—'}
                      </dd>
                    </div>
                    <div>
                      <dt>Memory</dt>
                      <dd>
                        {isRunning && metric ? formatMemory(metric.memory) : '—'}
                      </dd>
                    </div>
                    {isRunning ? (
                      <div>
                        <dt>Processes</dt>
                        <dd>{metric ? metric.processCount : '—'}</dd>
                      </div>
                    ) : null}
                  </dl>
                  <div className="project-actions">
                    {isRunning ? (
                      <>
                        <button
                          className="button button-stop"
                          disabled={busy}
                          onClick={() =>
                            void workspace.projectAction(project.id, 'stop')
                          }
                        >
                          {busy ? (
                            <LoaderCircle size={13} className="spin" />
                          ) : (
                            <Square size={11} fill="currentColor" />
                          )}
                          Stop
                        </button>
                        <IconButton
                          label={`Restart ${project.name}`}
                          disabled={busy}
                          onClick={() =>
                            void workspace.projectAction(project.id, 'restart')
                          }
                        >
                          <RotateCw size={15} />
                        </IconButton>
                      </>
                    ) : (
                      <button
                        className="button button-start"
                        disabled={busy || !desktop}
                        onClick={() =>
                          void workspace.projectAction(project.id, 'start')
                        }
                      >
                        {busy ? (
                          <LoaderCircle size={13} className="spin" />
                        ) : (
                          <Play size={12} fill="currentColor" />
                        )}
                        Start
                      </button>
                    )}
                    <button
                      className="button button-quiet"
                      onClick={() => setLogs(project)}
                    >
                      <FileText size={14} />
                      Logs
                    </button>
                    <span className="spacer" />
                    <IconButton
                      label={`Edit ${project.name}`}
                      disabled={busy || isRunning}
                      onClick={() => setDialog(project)}
                    >
                      <Pencil size={14} />
                    </IconButton>
                    <IconButton
                      label={`Remove ${project.name}`}
                      disabled={busy || isRunning}
                      onClick={() => setRemove(project)}
                    >
                      <Trash2 size={14} />
                    </IconButton>
                  </div>
                </article>
              );
            })}
          </div>
        ) : projects.length ? (
          <div className="empty-state">
            <Search size={26} />
            <h2>Nothing matches</h2>
            <p>Try another name or folder, or show all projects.</p>
            <button
              className="button button-secondary"
              onClick={() => {
                setQuery('');
                setFilter('all');
              }}
            >
              Clear filters
            </button>
          </div>
        ) : (
          <div className="empty-state projects-empty">
            <div className="empty-prompt" aria-hidden="true">
              <span>&gt;</span> npm run dev<i />
            </div>
            <h2>A home for every project.</h2>
            <p>
              Add a local folder and the command that starts it. Your files stay
              exactly where they are.
            </p>
            <button
              className="button button-primary"
              onClick={() => setDialog('new')}
            >
              <Plus size={16} />
              Add your first project
            </button>
          </div>
        )}
        <p className="page-note">
          CPU, memory and process count per project cover the whole process
          tree started from it.{' '}
          <button
            className="text-link"
            onClick={() => workspace.navigate('settings')}
          >
            Storage and security
          </button>
        </p>
        {info?.storageError ? (
          <div className="inline-error">{info.storageError}</div>
        ) : null}
        {dialog ? (
          <ProjectDialog
            project={dialog === 'new' ? null : dialog}
            onClose={() => setDialog(null)}
          />
        ) : null}
        {logs ? (
          <LogsDialog
            project={logs}
            session={projectSessions.get(logs.id)}
            onClose={() => setLogs(null)}
          />
        ) : null}
        {remove ? (
          <Modal
            title="Remove project?"
            subtitle={`${remove.name} will be removed from OLUZA Shell.`}
            onClose={() => {
              if (!removing) setRemove(null);
            }}
          >
            <div className="confirm-body">
              <p>
                The folder and its files stay on disk. You can add the project
                again at any time.
              </p>
            </div>
            <div className="form-footer">
              <button
                className="button button-secondary"
                disabled={removing}
                onClick={() => setRemove(null)}
              >
                Cancel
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
                Remove project
              </button>
            </div>
          </Modal>
        ) : null}
      </div>
    </div>
  );
}
