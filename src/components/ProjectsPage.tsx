import { useState } from 'react';
import {
  Copy,
  Cpu,
  FileText,
  HardDrive,
  ListChecks,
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
import { desktop, errorMessage } from '../api';
import { formatMemory, shellLabel, shellPrompt } from '../types';
import type { Project } from '../types';
import { workspace, useWorkspace } from '../workspace';
import { Badge, IconButton, Modal, StripeMeter } from './ui';
import StacksSection from './StacksSection';
import { t } from '../i18n';
import { ProjectDialog } from './ProjectDialog';
import { UsageSparkline, PortLink, RestartNotice } from './ProjectWidgets';
import { TasksDialog } from './ProjectTasksDialog';
import { LogsDialog } from './ProjectLogsDialog';

export default function ProjectsPage() {
  const {
    projects,
    stacks,
    sessions,
    resources,
    busyProjects,
    info,
    settings,
  } = useWorkspace();
  const [dialog, setDialog] = useState<Project | 'new' | null>(null);
  const [remove, setRemove] = useState<Project | null>(null);
  const [removing, setRemoving] = useState(false);
  const [logs, setLogs] = useState<Project | null>(null);
  const [tasks, setTasks] = useState<Project | null>(null);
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
      workspace.notify(errorMessage(e), true);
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
              <h1>{t('projects.title')}</h1>
              <p>
                {projects.length
                  ? t('projects.summary', { running, count: projects.length })
                  : t('projects.summaryEmpty')}
              </p>
            </div>
          </div>
          <button
            className="button button-primary"
            onClick={() => setDialog('new')}
          >
            <Plus size={16} />
            {t('projects.form.add')}
          </button>
        </header>

        {settings.showProjectsUsage ? (
          <section
            className="system-strip"
            aria-label={t('projects.system.label')}
          >
            <div className="sys-cell">
              <span className="sys-label">
                <Cpu size={14} />
                {t('status.cpu')}
              </span>
              <span className="sys-value">
                {measured ? resources.cpu.toFixed(1) : '—'}
                <small>%</small>
              </span>
              <StripeMeter
                value={measured ? resources.cpu : 0}
                segments={44}
                label={t('projects.system.cpuUsage')}
              />
            </div>
            <div className="sys-cell">
              <span className="sys-label">
                <MemoryStick size={14} />
                {t('projects.system.memory')}
              </span>
              <span className="sys-value">
                {measured ? formatMemory(resources.usedMemory) : '—'}
                <small>
                  {t('projects.system.of', {
                    total: measured ? formatMemory(resources.totalMemory) : '—',
                  })}
                </small>
              </span>
              <StripeMeter
                value={measured ? memoryPercent : 0}
                segments={44}
                label={t('projects.system.memoryUsage')}
              />
            </div>
            <div className="sys-cell">
              <span className="sys-label">
                <HardDrive size={14} />
                {t('projects.system.processes')}
              </span>
              <span className="sys-value">
                {measured ? resources.processCount : '—'}
              </span>
              <span className="sys-foot">
                {measured
                  ? t('projects.system.sampled')
                  : t('projects.system.waiting')}
              </span>
            </div>
          </section>
        ) : null}

        <StacksSection />

        <div className="project-toolbar">
          <div
            className="filter-tabs"
            role="group"
            aria-label={t('projects.filters.label')}
          >
            {(['all', 'running', 'stopped'] as const).map((value) => (
              <button
                key={value}
                className={filter === value ? 'active' : ''}
                aria-pressed={filter === value}
                onClick={() => setFilter(value)}
              >
                {value === 'all'
                  ? t('projects.filters.all')
                  : value === 'running'
                    ? t('status.running')
                    : t('status.stopped')}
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
              aria-label={t('projects.filters.search')}
              placeholder={t('projects.filters.searchPlaceholder')}
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
            {query ? (
              <IconButton
                label={t('projects.filters.clearSearch')}
                onClick={() => setQuery('')}
              >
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
              const isWaiting = session?.restartState === 'waiting';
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
                      <div
                        className="project-path"
                        dir="ltr"
                        title={project.directory}
                      >
                        {project.directory}
                      </div>
                    </div>
                    <span className="project-badges">
                      {isRunning && session?.readiness ? (
                        <Badge
                          tone={
                            session.readiness === 'ready'
                              ? 'success'
                              : 'warning'
                          }
                        >
                          {session.readiness === 'ready'
                            ? t('status.ready')
                            : t('status.starting')}
                        </Badge>
                      ) : null}
                      <Badge
                        tone={
                          isRunning
                            ? 'success'
                            : isWaiting
                              ? 'warning'
                              : 'neutral'
                        }
                      >
                        <i />
                        {isRunning
                          ? t('status.running')
                          : isWaiting
                            ? t('status.restarting')
                            : t('status.stopped')}
                      </Badge>
                    </span>
                  </header>
                  <div className="project-command" dir="ltr">
                    <span className="command-prefix">
                      {shellPrompt(project.shell)}
                    </span>
                    <code title={project.command}>{project.command}</code>
                    <IconButton
                      label={t('projects.copyCommand', { name: project.name })}
                      onClick={() => {
                        navigator.clipboard
                          .writeText(project.command)
                          .then(() =>
                            workspace.notify(t('projects.commandCopied')),
                          )
                          .catch(() =>
                            workspace.notify(
                              t('terminal.clipboardDenied'),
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
                      <dt>{t('newSession.shell')}</dt>
                      <dd>{shellLabel(project.shell)}</dd>
                    </div>
                    <div>
                      <dt>
                        {isRunning
                          ? t('projects.facts.process')
                          : t('projects.facts.lastRun')}
                      </dt>
                      <dd>
                        {isRunning
                          ? `${t('sessions.pid', { pid: session.pid ?? '—' })}${session.containment !== 'job' ? ` · ${t('containment.label')}` : ''}`
                          : session?.exitCode != null
                            ? t('terminal.exited', { code: session.exitCode })
                            : t('projects.facts.never')}
                      </dd>
                    </div>
                    {settings.showProjectsUsage ? (
                      <>
                        <div>
                          <dt>{t('status.cpu')}</dt>
                          <dd>
                            {isRunning
                              ? metric
                                ? `${metric.cpu.toFixed(1)}%`
                                : t('projects.facts.sampling')
                              : '—'}
                          </dd>
                        </div>
                        <div>
                          <dt>{t('projects.system.memory')}</dt>
                          <dd>
                            {isRunning && metric
                              ? formatMemory(metric.memory)
                              : '—'}
                          </dd>
                        </div>
                      </>
                    ) : null}
                    {isRunning ? (
                      <div>
                        <dt>{t('projects.system.processes')}</dt>
                        <dd>{metric ? metric.processCount : '—'}</dd>
                      </div>
                    ) : null}
                    {isRunning ? (
                      <div className="project-ports">
                        <dt>{t('projects.facts.ports')}</dt>
                        <dd>
                          {metric?.ports.length
                            ? metric.ports.map((port) => (
                                <PortLink port={port} key={port} />
                              ))
                            : '—'}
                        </dd>
                      </div>
                    ) : null}
                  </dl>
                  {settings.showProjectsUsage && isRunning && metric ? (
                    <UsageSparkline
                      projectId={project.id}
                      sampledAt={resources.sampledAt}
                    />
                  ) : null}
                  {session ? <RestartNotice session={session} /> : null}
                  <div className="project-actions">
                    {isWaiting ? (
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
                        {t('projects.stop')}
                      </button>
                    ) : isRunning ? (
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
                          {t('projects.stop')}
                        </button>
                        <IconButton
                          label={t('projects.restart', { name: project.name })}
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
                        {t('projects.startShort')}
                      </button>
                    )}
                    <button
                      className="button button-quiet"
                      onClick={() => setLogs(project)}
                    >
                      <FileText size={14} />
                      {t('projects.logs')}
                    </button>
                    <IconButton
                      label={t('projects.tasks.open', { name: project.name })}
                      onClick={() => setTasks(project)}
                    >
                      <ListChecks size={15} />
                    </IconButton>
                    <span className="spacer" />
                    <IconButton
                      label={t('projects.edit', { name: project.name })}
                      disabled={busy || isRunning}
                      onClick={() => setDialog(project)}
                    >
                      <Pencil size={14} />
                    </IconButton>
                    <IconButton
                      label={t('projects.remove', { name: project.name })}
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
            <h2>{t('projects.noMatchTitle')}</h2>
            <p>{t('projects.noMatchBody')}</p>
            <button
              className="button button-secondary"
              onClick={() => {
                setQuery('');
                setFilter('all');
              }}
            >
              {t('projects.clearFilters')}
            </button>
          </div>
        ) : (
          <div className="empty-state projects-empty">
            <div className="empty-prompt" dir="ltr" aria-hidden="true">
              <span>&gt;</span> npm run dev
              <i />
            </div>
            <h2>{t('projects.emptyTitle')}</h2>
            <p>{t('projects.emptyBody')}</p>
            <button
              className="button button-primary"
              onClick={() => setDialog('new')}
            >
              <Plus size={16} />
              {t('projects.addFirst')}
            </button>
          </div>
        )}
        <p className="page-note">
          {t('projects.note')}{' '}
          <button
            className="text-link"
            onClick={() => workspace.navigate('settings')}
          >
            {t('projects.storageLink')}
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
        {tasks ? (
          <TasksDialog project={tasks} onClose={() => setTasks(null)} />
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
            title={t('projects.removeTitle')}
            subtitle={t('projects.removeSubtitle', { name: remove.name })}
            onClose={() => {
              if (!removing) setRemove(null);
            }}
          >
            <div className="confirm-body">
              <p>{t('projects.removeBody')}</p>
              {stacks.some((s) =>
                s.members.some((m) => m.projectId === remove.id),
              ) ? (
                <p>
                  {t('projects.removeStacks', {
                    stacks: stacks
                      .filter((s) =>
                        s.members.some((m) => m.projectId === remove.id),
                      )
                      .map((s) => s.name)
                      .join(t('common.listSeparator')),
                  })}
                </p>
              ) : null}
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
                {t('projects.removeConfirm')}
              </button>
            </div>
          </Modal>
        ) : null}
      </div>
    </div>
  );
}
