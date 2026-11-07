import { useState } from 'react';
import type { FormEvent } from 'react';
import {
  ArrowDown,
  ArrowUp,
  GripVertical,
  Layers,
  LoaderCircle,
  Pencil,
  Play,
  Plus,
  RotateCw,
  Square,
  Trash2,
  X,
} from 'lucide-react';
import { desktop, errorMessage } from '../api';
import type {
  MemberState,
  Project,
  Session,
  Stack,
  StackMember,
  StackStatus,
  WaitFor,
} from '../types';
import { workspace, useWorkspace } from '../workspace';
import { Badge, IconButton, Modal } from './ui';

const DEFAULT_TIMEOUT = 120;

type WaitKind = 'ready' | 'started' | 'exit0' | 'delay';

const WAIT_LABELS: Record<WaitKind, string> = {
  ready: 'Port is open',
  started: 'Nothing (start the next)',
  exit0: 'Exits with code 0',
  delay: 'A delay',
};

function waitKind(wait: WaitFor): WaitKind {
  return wait.startsWith('delay:') ? 'delay' : (wait as WaitKind);
}

function delaySeconds(wait: WaitFor) {
  return wait.startsWith('delay:') ? Number(wait.slice(6)) : 5;
}

function waitSummary(member: StackMember) {
  const kind = waitKind(member.waitFor);
  if (kind === 'delay') return `then ${delaySeconds(member.waitFor)} s`;
  if (kind === 'started') return 'no wait';
  return `${kind === 'ready' ? 'until a port opens' : 'until it exits 0'} · ${member.timeoutSec} s`;
}

/**
 * What a member is doing. While a stack starts or stops its own status says;
 * otherwise the project's session does, so a project started or stopped on its
 * own card shows here too.
 */
function memberState(
  member: StackMember,
  status: StackStatus | undefined,
  session: Session | undefined,
): { state: MemberState; message?: string } {
  const own = status?.members.find((m) => m.projectId === member.projectId);
  if (own && (status?.phase === 'starting' || status?.phase === 'stopping'))
    return own;
  if (own?.state === 'failed') return own;
  const running = session?.status === 'running';
  if (member.waitFor === 'exit0') {
    if (running) return { state: 'starting' };
    return {
      state:
        own?.state === 'ready' && session?.exitCode === 0 ? 'ready' : 'idle',
    };
  }
  if (!running) return { state: 'idle' };
  return {
    state:
      member.waitFor === 'ready' && session?.readiness === 'starting'
        ? 'starting'
        : 'ready',
  };
}

function StateBadge({
  state,
  member,
}: {
  state: MemberState;
  member: StackMember;
}) {
  const tone =
    state === 'ready'
      ? 'success'
      : state === 'failed'
        ? 'danger'
        : state === 'starting' || state === 'stopping'
          ? 'warning'
          : state === 'waiting'
            ? 'accent'
            : 'neutral';
  const label =
    state === 'ready'
      ? member.waitFor === 'exit0'
        ? 'Done'
        : 'Ready'
      : state === 'idle'
        ? 'Stopped'
        : state[0].toUpperCase() + state.slice(1);
  return (
    <Badge tone={tone}>
      {state === 'starting' || state === 'stopping' ? (
        <LoaderCircle size={11} className="spin" />
      ) : (
        <i />
      )}
      {label}
    </Badge>
  );
}

function StackCard({ stack, onEdit }: { stack: Stack; onEdit: () => void }) {
  const { projects, sessions, stackStatuses, busyStacks } = useWorkspace();
  const status = stackStatuses[stack.id];
  const phase = status?.phase ?? 'idle';
  const busy = busyStacks.includes(stack.id);
  const rows = stack.members.map((member) => {
    const session = sessions.find((s) => s.projectId === member.projectId);
    return {
      member,
      project: projects.find((p) => p.id === member.projectId),
      ...memberState(member, status, session),
      running: session?.status === 'running',
    };
  });
  const anyRunning = rows.some((r) => r.running);
  const starting = phase === 'starting';
  const stopping = phase === 'stopping';
  const failed = phase === 'failed';
  return (
    <article
      className={`stack-card ${anyRunning ? 'stack-running' : ''} ${failed ? 'stack-failed' : ''}`}
      aria-label={`Stack ${stack.name}`}
    >
      <header className="project-card-head">
        <div>
          <h3>{stack.name}</h3>
          <div className="stack-sub">
            {stack.members.length}{' '}
            {stack.members.length === 1 ? 'project' : 'projects'} · in order
          </div>
        </div>
        <span className="project-badges">
          {starting ? <Badge tone="warning">Starting</Badge> : null}
          {stopping ? <Badge tone="warning">Stopping</Badge> : null}
          {failed ? <Badge tone="danger">Failed</Badge> : null}
          {phase === 'started' && anyRunning ? (
            <Badge tone="success">Started</Badge>
          ) : null}
        </span>
      </header>
      {rows.length ? (
        <ol className="stack-members">
          {rows.map(({ member, project, state, message }, index) => (
            <li key={member.projectId} className={`stack-member is-${state}`}>
              <span className="stack-index" aria-hidden="true">
                {(index + 1).toString().padStart(2, '0')}
              </span>
              <div className="stack-member-text">
                <span className="stack-member-name">
                  {project?.name ?? 'Missing project'}
                </span>
                <small>{message ?? waitSummary(member)}</small>
              </div>
              <StateBadge state={state} member={member} />
            </li>
          ))}
        </ol>
      ) : (
        <p className="stack-sub">
          This stack has no projects. Edit it to add some.
        </p>
      )}
      <div className="project-actions">
        <button
          className="button button-start"
          disabled={busy || starting || stopping || !rows.length || !desktop}
          onClick={() => void workspace.stackAction(stack.id, 'start')}
        >
          {starting ? (
            <LoaderCircle size={13} className="spin" />
          ) : (
            <Play size={12} fill="currentColor" />
          )}
          Start all
        </button>
        <button
          className="button button-stop"
          disabled={busy || stopping || !(anyRunning || starting || failed)}
          onClick={() => void workspace.stackAction(stack.id, 'stop')}
        >
          {stopping ? (
            <LoaderCircle size={13} className="spin" />
          ) : (
            <Square size={11} fill="currentColor" />
          )}
          {failed ? 'Stop started members' : 'Stop all'}
        </button>
        <IconButton
          label={`Restart stack ${stack.name}`}
          disabled={busy || starting || stopping || !anyRunning}
          onClick={() => void workspace.stackAction(stack.id, 'restart')}
        >
          <RotateCw size={15} />
        </IconButton>
        <span className="spacer" />
        <IconButton
          label={`Edit stack ${stack.name}`}
          disabled={busy || starting || stopping}
          onClick={onEdit}
        >
          <Pencil size={14} />
        </IconButton>
      </div>
    </article>
  );
}

/** A member row of the editor. */
type Row = StackMember & { key: string };

function newStackId() {
  return crypto.randomUUID();
}

function StackDialog({
  stack,
  projects,
  onClose,
}: {
  stack: Stack | null;
  projects: Project[];
  onClose: () => void;
}) {
  const [name, setName] = useState(stack?.name ?? '');
  const [rows, setRows] = useState<Row[]>(
    (stack?.members ?? []).map((m) => ({ ...m, key: m.projectId })),
  );
  const [adding, setAdding] = useState('');
  const [dragging, setDragging] = useState<number | null>(null);
  const [saving, setSaving] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [error, setError] = useState('');
  const available = projects.filter(
    (p) => !rows.some((r) => r.projectId === p.id),
  );
  const projectName = (id: string) =>
    projects.find((p) => p.id === id)?.name ?? 'Missing project';

  function change(index: number, patch: Partial<StackMember>) {
    setRows(rows.map((r, i) => (i === index ? { ...r, ...patch } : r)));
  }
  function move(from: number, to: number) {
    if (to < 0 || to >= rows.length || from === to) return;
    const next = [...rows];
    const [moved] = next.splice(from, 1);
    next.splice(to, 0, moved);
    setRows(next);
  }
  function add(projectId: string) {
    if (!projectId) return;
    setRows([
      ...rows,
      {
        key: projectId,
        projectId,
        waitFor: 'ready',
        timeoutSec: DEFAULT_TIMEOUT,
      },
    ]);
    setAdding('');
  }
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (!rows.length) {
      setError('Add at least one project to the stack.');
      return;
    }
    setSaving(true);
    setError('');
    try {
      await workspace.saveStack({
        id: stack?.id ?? newStackId(),
        name: name.trim(),
        members: rows.map(({ projectId, waitFor, timeoutSec }) => ({
          projectId,
          waitFor,
          timeoutSec,
        })),
      });
      onClose();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setSaving(false);
    }
  }
  async function remove() {
    if (!stack) return;
    setSaving(true);
    try {
      await workspace.removeStack(stack.id);
      onClose();
    } catch (e) {
      setError(errorMessage(e));
      setSaving(false);
    }
  }
  return (
    <Modal
      title={stack ? 'Edit stack' : 'New stack'}
      subtitle="Projects start from the top down and stop from the bottom up."
      wide
      onClose={() => {
        if (!saving) onClose();
      }}
    >
      <form onSubmit={(event) => void submit(event)} className="project-form">
        <div className="form-field">
          <label htmlFor="stack-name">Stack name</label>
          <input
            id="stack-name"
            autoFocus
            required
            maxLength={100}
            value={name}
            onChange={(event) => setName(event.target.value)}
            placeholder="API and web"
            disabled={saving}
          />
        </div>
        <fieldset>
          <legend>Projects, in start order</legend>
          {rows.length ? (
            <ol className="stack-editor-list">
              {rows.map((row, index) => {
                const kind = waitKind(row.waitFor);
                const label = projectName(row.projectId);
                return (
                  <li
                    key={row.key}
                    className={`stack-editor-row ${dragging === index ? 'dragging' : ''}`}
                    draggable={!saving}
                    onDragStart={(event) => {
                      setDragging(index);
                      event.dataTransfer.effectAllowed = 'move';
                    }}
                    onDragOver={(event) => {
                      if (dragging === null) return;
                      event.preventDefault();
                      if (dragging !== index) {
                        move(dragging, index);
                        setDragging(index);
                      }
                    }}
                    onDrop={(event) => event.preventDefault()}
                    onDragEnd={() => setDragging(null)}
                  >
                    <span className="stack-grip" aria-hidden="true">
                      <GripVertical size={14} />
                    </span>
                    <span className="stack-index" aria-hidden="true">
                      {(index + 1).toString().padStart(2, '0')}
                    </span>
                    <span className="stack-member-name" title={label}>
                      {label}
                    </span>
                    <label className="stack-field">
                      <span>Wait for</span>
                      <select
                        aria-label={`What to wait for after ${label}`}
                        value={kind}
                        disabled={saving}
                        onChange={(event) => {
                          const next = event.target.value as WaitKind;
                          change(index, {
                            waitFor:
                              next === 'delay'
                                ? `delay:${delaySeconds(row.waitFor)}`
                                : next,
                          });
                        }}
                      >
                        {(Object.keys(WAIT_LABELS) as WaitKind[]).map((k) => (
                          <option key={k} value={k}>
                            {WAIT_LABELS[k]}
                          </option>
                        ))}
                      </select>
                    </label>
                    {kind === 'delay' ? (
                      <label className="stack-field stack-seconds">
                        <span>Seconds</span>
                        <input
                          type="number"
                          aria-label={`Delay after ${label}, in seconds`}
                          min={1}
                          max={3600}
                          required
                          value={delaySeconds(row.waitFor)}
                          disabled={saving}
                          onChange={(event) =>
                            change(index, {
                              waitFor: `delay:${Math.round(Number(event.target.value) || 0)}`,
                            })
                          }
                        />
                      </label>
                    ) : kind === 'started' ? (
                      <span className="stack-field stack-seconds" />
                    ) : (
                      <label className="stack-field stack-seconds">
                        <span>Timeout (s)</span>
                        <input
                          type="number"
                          aria-label={`Timeout for ${label}, in seconds`}
                          min={1}
                          max={3600}
                          required
                          value={row.timeoutSec}
                          disabled={saving}
                          onChange={(event) =>
                            change(index, {
                              timeoutSec: Math.round(
                                Number(event.target.value) || 0,
                              ),
                            })
                          }
                        />
                      </label>
                    )}
                    <span className="stack-row-actions">
                      <IconButton
                        label={`Move ${label} up`}
                        disabled={saving || index === 0}
                        onClick={() => move(index, index - 1)}
                      >
                        <ArrowUp size={13} />
                      </IconButton>
                      <IconButton
                        label={`Move ${label} down`}
                        disabled={saving || index === rows.length - 1}
                        onClick={() => move(index, index + 1)}
                      >
                        <ArrowDown size={13} />
                      </IconButton>
                      <IconButton
                        label={`Take ${label} out of the stack`}
                        disabled={saving}
                        onClick={() =>
                          setRows(rows.filter((_, i) => i !== index))
                        }
                      >
                        <X size={13} />
                      </IconButton>
                    </span>
                  </li>
                );
              })}
            </ol>
          ) : (
            <p className="stack-sub">
              No projects yet. Add the first one below.
            </p>
          )}
          {available.length ? (
            <div className="stack-add">
              <select
                aria-label="Project to add"
                value={adding}
                disabled={saving}
                onChange={(event) => add(event.target.value)}
              >
                <option value="">Add a project…</option>
                {available.map((p) => (
                  <option key={p.id} value={p.id}>
                    {p.name}
                  </option>
                ))}
              </select>
            </div>
          ) : null}
          <small>
            “Port is open” waits until the project listens on a port. “Exits
            with code 0” suits a setup step, such as migrations.
          </small>
        </fieldset>
        {error ? <div className="inline-error">{error}</div> : null}
        <div className="form-footer">
          {stack ? (
            confirmDelete ? (
              <button
                type="button"
                className="button button-danger"
                disabled={saving}
                onClick={() => void remove()}
              >
                <Trash2 size={14} />
                Delete this stack
              </button>
            ) : (
              <button
                type="button"
                className="button button-quiet"
                disabled={saving}
                onClick={() => setConfirmDelete(true)}
              >
                <Trash2 size={14} />
                Delete stack
              </button>
            )
          ) : null}
          <span className="spacer" />
          <button
            type="button"
            className="button button-secondary"
            disabled={saving}
            onClick={onClose}
          >
            Cancel
          </button>
          <button
            type="submit"
            className="button button-primary"
            disabled={saving || !desktop}
          >
            {saving ? <LoaderCircle size={14} className="spin" /> : null}
            Save stack
          </button>
        </div>
      </form>
    </Modal>
  );
}

/** The "Stacks" section above the project cards. */
export default function StacksSection() {
  const { stacks, projects } = useWorkspace();
  const [editing, setEditing] = useState<Stack | 'new' | null>(null);
  if (!projects.length && !stacks.length) return null;
  return (
    <section className="stacks-section" aria-labelledby="stacks-heading">
      <div className="stacks-head">
        <h2 id="stacks-heading">
          <Layers size={15} />
          Stacks
        </h2>
        <button
          className="button button-secondary"
          disabled={!projects.length}
          onClick={() => setEditing('new')}
        >
          <Plus size={15} />
          New stack
        </button>
      </div>
      {stacks.length ? (
        <div className="project-grid">
          {stacks.map((stack) => (
            <StackCard
              key={stack.id}
              stack={stack}
              onEdit={() => setEditing(stack)}
            />
          ))}
        </div>
      ) : (
        <p className="stacks-empty">
          Start several projects in order with one click, such as an API and
          then the web app that uses it.
        </p>
      )}
      {editing ? (
        <StackDialog
          stack={editing === 'new' ? null : editing}
          projects={projects}
          onClose={() => setEditing(null)}
        />
      ) : null}
    </section>
  );
}
