import { useEffect, useMemo, useRef, useState } from 'react';

import type { KeyboardEvent } from 'react';

import type { Layout, ProjectTask } from '../types';

import { canPin, isSsh, shellChoices, shellLabel } from '../types';
import { groupCount } from '../groups';

import { workspace, useWorkspace } from '../workspace';
import { Kbd, Modal } from './ui';
import { api, desktop } from '../api';
import { exportOutput } from '../exportOutput';
import { blockViewOf } from '../blockView';
import { hintKeys, keysFor } from '../keybindings';
import { t, useLanguage } from '../i18n';

interface Command {
  id: string;

  label: string;

  group: string;

  /** The command's shortcut, as it is bound now. */
  keys?: string;

  /** Searched and shown on hover, such as a saved command's line. */
  detail?: string;

  run: () => void;
}

const LAYOUTS = [
  [1, 'layout.single'],

  [2, 'layout.split2'],

  [4, 'layout.split4'],
] as const satisfies readonly (readonly [Layout, string])[];

/** Every project's tasks, read once each time the palette opens. */
function useAllTasks() {
  const { projects } = useWorkspace();
  const [tasks, setTasks] = useState<Record<string, ProjectTask[]>>({});
  useEffect(() => {
    if (!desktop) return;
    let current = true;
    for (const { id } of projects)
      api
        .listProjectTasks(id)
        .then((groups) => {
          if (current)
            setTasks((all) => ({
              ...all,
              [id]: groups.flatMap((group) => group.tasks),
            }));
        })
        // Its folder is gone or can't be read: it has nothing to offer.
        .catch(() => {});
    return () => {
      current = false;
    };
  }, [projects]);
  return tasks;
}

function useCommands(): Command[] {
  const tasks = useAllTasks();
  const {
    shells,
    sessions,
    projects,
    stacks,
    panes,
    focusedPane,
    settings,
    layout,
    hosts,
    savedCommands,
  } = useWorkspace();
  const language = useLanguage();
  return useMemo(() => {
    const active = panes[focusedPane];

    const current = sessions.find((s) => s.id === active && !s.projectId);

    const commands: Command[] = shellChoices(
      shells,

      undefined,

      settings.showToolWslDistributions,
    )
      .filter((shell) => shell.available)

      .map((shell) => ({
        id: `new-${shell.id}`,

        label: t('palette.newSession', { shell: shell.label }),

        group: t('palette.groups.session'),

        keys:
          shell.id === settings.defaultShell
            ? hintKeys(keysFor('newSession', settings.keybindings))
            : undefined,

        run: () => void workspace.createSession(shell.id),
      }));

    for (const host of hosts)
      commands.push({
        id: `connect-${host.id}`,
        label: t('palette.connectTo', { host: host.name }),
        group: t('palette.groups.session'),
        run: () => void workspace.connectHost(host.id),
      });
    for (const saved of savedCommands)
      commands.push({
        id: `saved-${saved.id}`,
        label: saved.name,
        detail: saved.command,
        group:
          projects.find((p) => p.id === saved.projectId)?.name ??
          t('palette.groups.saved'),
        run: () => workspace.runCommand(saved),
      });
    commands.push({
      id: 'add-command',
      label: t('palette.addCommand'),
      group: t('palette.groups.saved'),
      run: () => workspace.editCommand(),
    });
    commands.push({
      id: 'manage-hosts',
      label: t('palette.manageHosts'),
      group: t('palette.groups.session'),
      run: () => workspace.navigate('hosts'),
    });

    if (current)
      commands.push({
        id: 'close',

        label: t('palette.close', { name: current.name }),

        group: t('palette.groups.session'),

        keys: hintKeys(keysFor('closeSession', settings.keybindings)),

        run: () => void workspace.closeSession(current.id),
      });

    if (current)
      commands.push({
        id: 'save-output',
        label: t('palette.saveOutput'),
        group: t('palette.groups.terminal'),
        run: () => void exportOutput(current.id, current.name),
      });

    commands.push({
      id: 'quick-tools',
      label: t('palette.tools'),
      detail: 'JSON JWT Base64 Unix',
      group: t('palette.groups.app'),
      run: () => workspace.openTools(),
    });

    commands.push({
      id: 'free-port',
      label: t('palette.freePort'),
      group: t('palette.groups.terminal'),
      run: workspace.openFreePort,
    });

    if (current && settings.commandBlocks)
      commands.push({
        id: 'last-failed',
        label: t('palette.lastFailed'),
        group: t('palette.groups.terminal'),
        run: () => {
          if (!blockViewOf(current.id)?.jumpToLastFailed())
            workspace.notify(t('blocks.noFailed'));
        },
      });

    if (!shellChoices(shells).length || isSsh(settings.defaultShell)) {
      // Nothing to pin: no shell, or the default is an SSH host.
    } else
      commands.push({
        id: 'new-pinned',
        label: t('palette.newPinned', {
          shell: shellLabel(settings.defaultShell),
        }),
        group: t('palette.groups.session'),
        run: () => void workspace.createPinnedSession(settings.defaultShell),
      });

    if (current && canPin(current))
      commands.push({
        id: 'pin',
        label: current.pinned ? t('palette.unpin') : t('palette.pin'),
        group: t('palette.groups.session'),
        run: () => void workspace.pinSession(current.id, !current.pinned),
      });

    if (current)
      commands.push({
        id: 'rename',

        label: t('palette.rename'),

        group: t('palette.groups.session'),

        run: () => {
          workspace.navigate('terminal');
          setTimeout(() => workspace.startRename(current.id, 'tab'), 60);
        },
      });

    for (const session of sessions.filter((s) => !s.projectId))
      commands.push({
        id: `switch-${session.id}`,

        label: t('palette.switchTo', { name: session.name }),

        group: t('palette.groups.session'),

        run: () => workspace.selectSession(session.id),
      });
    const tabCount = sessions.filter((s) => !s.projectId).length;
    for (let group = 0; group < groupCount(tabCount, layout); group++)
      commands.push({
        id: `group-${group}`,

        label: t('palette.goToGroup', { n: group + 1 }),

        group: t('palette.groups.session'),

        run: () => workspace.showGroup(group),
      });
    for (const [layout, label] of LAYOUTS)
      commands.push({
        id: `layout-${layout}`,

        label: t(label),

        group: t('palette.groups.layout'),

        run: () => workspace.setLayout(layout),
      });

    for (const project of projects) {
      const running = sessions.some(
        (s) => s.projectId === project.id && s.status === 'running',
      );

      const action = (name: 'start' | 'stop' | 'restart') => ({
        id: `${name}-${project.id}`,

        label: t(`palette.project.${name}`, { name: project.name }),

        group: t('palette.groups.project'),

        run: () => void workspace.projectAction(project.id, name),
      });

      commands.push(
        ...(running ? [action('stop'), action('restart')] : [action('start')]),
      );
    }

    for (const project of projects)
      for (const task of tasks[project.id] ?? [])
        commands.push({
          id: `task-${project.id}-${task.command}`,
          label: t('palette.runTask', {
            command: `\u2066${task.command}\u2069`,
          }),
          detail: task.detail,
          group: project.name,
          run: () =>
            void workspace.runLine(project.id, task.command, task.command),
        });

    for (const stack of stacks)
      for (const name of ['start', 'stop', 'restart'] as const)
        commands.push({
          id: `stack-${name}-${stack.id}`,

          label: t(`palette.stack.${name}`, { name: stack.name }),

          group: t('palette.groups.stack'),

          run: () => void workspace.stackAction(stack.id, name),
        });

    commands.push(
      {
        id: 'search',

        label: t('palette.search'),

        group: t('palette.groups.terminal'),

        run: () => workspace.openSearch(),
      },

      {
        id: 'search-all',

        label: t('palette.searchAll'),

        group: t('palette.groups.terminal'),

        keys: hintKeys(keysFor('searchAll', settings.keybindings)),

        run: () => workspace.openSearchAll(),
      },

      {
        id: 'settings',

        label: t('palette.settings'),

        group: t('palette.groups.app'),

        run: () => workspace.navigate('settings'),
      },

      {
        id: 'about',

        label: t('palette.about'),

        group: t('palette.groups.app'),

        run: () => workspace.navigate('about'),
      },
    );

    return commands;
  }, [
    shells,
    sessions,
    projects,
    stacks,
    panes,
    focusedPane,
    settings,
    layout,
    hosts,
    savedCommands,
    tasks,
    language,
  ]);
}

/** Every word typed has to appear in the command, in any order. */

function matches(command: Command, query: string) {
  const text =
    `${command.label} ${command.group} ${command.detail ?? ''}`.toLowerCase();

  return query

    .toLowerCase()

    .split(/\s+/)

    .every((word) => text.includes(word));
}

export default function CommandPalette({ onClose }: { onClose: () => void }) {
  const commands = useCommands();

  const [query, setQuery] = useState('');

  const [selected, setSelected] = useState(0);

  const list = useRef<HTMLUListElement>(null);

  const shown = useMemo(
    () => commands.filter((command) => matches(command, query)),

    [commands, query],
  );

  const current = Math.min(selected, Math.max(shown.length - 1, 0));

  useEffect(() => {
    list.current?.children[current]?.scrollIntoView({ block: 'nearest' });
  }, [current]);

  function run(command: Command | undefined) {
    if (!command) return;

    onClose();

    // After the dialog has handed focus back, so that a command can move it.

    setTimeout(command.run);
  }

  function key(event: KeyboardEvent) {
    const count = shown.length;

    if (event.key === 'Enter') {
      event.preventDefault();

      run(shown[current]);
    } else if (
      count &&
      (event.key === 'ArrowDown' || event.key === 'ArrowUp')
    ) {
      event.preventDefault();

      const step = event.key === 'ArrowDown' ? 1 : count - 1;

      setSelected((current + step) % count);
    }
  }

  return (
    <Modal title={t('palette.title')} onClose={onClose}>
      <input
        className="palette-input"

        role="combobox"

        aria-label={t('palette.searchLabel')}

        aria-expanded="true"

        aria-controls="palette-list"

        aria-activedescendant={
          shown[current] ? `palette-${shown[current].id}` : undefined
        }

        placeholder={t('palette.placeholder')}

        spellCheck={false}

        value={query}

        onChange={(event) => {
          setQuery(event.target.value);

          setSelected(0);
        }}

        onKeyDown={key}
      />

      <ul id="palette-list" className="palette-list" role="listbox" ref={list}>
        {shown.map((command, index) => (
          <li
            key={command.id}

            id={`palette-${command.id}`}

            role="option"

            aria-selected={index === current}

            className={index === current ? 'selected' : ''}

            onMouseEnter={() => setSelected(index)}

            onClick={() => run(command)}
          >
            <span title={command.detail}>{command.label}</span>

            {command.keys ? <Kbd>{command.keys}</Kbd> : null}

            <small>{command.group}</small>
          </li>
        ))}

        {shown.length ? null : (
          <li className="palette-empty">{t('palette.empty')}</li>
        )}
      </ul>
    </Modal>
  );
}
