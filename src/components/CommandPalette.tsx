import { useEffect, useMemo, useRef, useState } from 'react';

import type { KeyboardEvent } from 'react';

import type { Layout } from '../types';

import { shellChoices } from '../types';

import { workspace, useWorkspace } from '../workspace';

import { MAX_PAGES } from '../pages';

import { Modal } from './ui';

interface Command {
  id: string;

  label: string;

  group: string;

  run: () => void;
}

const LAYOUTS: [Layout, string][] = [
  [1, 'Single panel'],

  [2, 'Split 2'],

  [4, 'Split 4'],
];

function useCommands(): Command[] {
  const {
    shells,

    sessions,

    projects,

    panes,

    focusedPane,

    settings,

    pages,

    currentPage,

    pageOf,
  } = useWorkspace();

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

        label: `New ${shell.label} session`,

        group: 'Session',

        run: () => void workspace.createSession(shell.id),
      }));

    if (current)
      commands.push({
        id: 'close',

        label: `Close ${current.name}`,

        group: 'Session',

        run: () => void workspace.closeSession(current.id),
      });

    for (const session of sessions.filter((s) => !s.projectId))
      commands.push({
        id: `switch-${session.id}`,

        label: `Switch to ${session.name}`,

        group: 'Session',

        run: () => workspace.selectSession(session.id),
      });

    const pageCount = pages.length;

    for (let index = 0; index < pageCount; index++)
      if (index !== currentPage)
        commands.push({
          id: `page-${index + 1}`,

          label: `Go to terminal page ${index + 1}`,

          group: 'Page',

          run: () => workspace.goToPage(index),
        });

    if (current) {
      const from = pages.findIndex((p) => p.id === pageOf[current.id]);

      const targets = Math.min(pageCount + 1, MAX_PAGES);

      for (let index = 0; index < targets; index++)
        if (index !== from)
          commands.push({
            id: `move-page-${index + 1}`,

            label: `Move session to page ${index + 1}`,

            group: 'Page',

            run: () => workspace.moveToPage(current.id, index),
          });
    }

    for (const [layout, label] of LAYOUTS)
      commands.push({
        id: `layout-${layout}`,

        label,

        group: 'Layout',

        run: () => workspace.setLayout(layout),
      });

    for (const project of projects) {
      const running = sessions.some(
        (s) => s.projectId === project.id && s.status === 'running',
      );

      const action = (verb: string, name: 'start' | 'stop' | 'restart') => ({
        id: `${name}-${project.id}`,

        label: `${verb} ${project.name}`,

        group: 'Project',

        run: () => void workspace.projectAction(project.id, name),
      });

      commands.push(
        ...(running
          ? [action('Stop', 'stop'), action('Restart', 'restart')]
          : [action('Start', 'start')]),
      );
    }

    commands.push(
      {
        id: 'search',

        label: 'Search terminal',

        group: 'Terminal',

        run: () => workspace.openSearch(),
      },

      {
        id: 'settings',

        label: 'Open Settings',

        group: 'App',

        run: () => workspace.navigate('settings'),
      },

      {
        id: 'about',

        label: 'Open About & Updates',

        group: 'App',

        run: () => workspace.navigate('about'),
      },
    );

    return commands;
  }, [
    shells,

    sessions,

    projects,

    panes,

    focusedPane,

    settings,

    pages,

    currentPage,

    pageOf,
  ]);
}

/** Every word typed has to appear in the command, in any order. */

function matches(command: Command, query: string) {
  const text = `${command.label} ${command.group}`.toLowerCase();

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
    <Modal title="Command palette" onClose={onClose}>
      <input
        className="palette-input"

        role="combobox"

        aria-label="Search commands"

        aria-expanded="true"

        aria-controls="palette-list"

        aria-activedescendant={
          shown[current] ? `palette-${shown[current].id}` : undefined
        }

        placeholder="Type a command"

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
            <span>{command.label}</span>

            <small>{command.group}</small>
          </li>
        ))}

        {shown.length ? null : <li className="palette-empty">No commands</li>}
      </ul>
    </Modal>
  );
}
