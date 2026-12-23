import { useState } from 'react';
import {
  Bookmark,
  Copy,
  LoaderCircle,
  Pencil,
  Play,
  Plus,
  Search,
  Trash2,
} from 'lucide-react';
import { desktop, errorMessage } from '../api';
import { t } from '../i18n';
import { hintKeys, keysFor } from '../keybindings';
import { commandMatches } from '../savedCommands';
import type { SavedCommand } from '../types';
import { useWorkspace, workspace } from '../workspace';
import { IconButton, Modal } from './ui';

function CommandRow({
  command,
  onRemove,
}: {
  command: SavedCommand;
  onRemove: () => void;
}) {
  const { name } = command;
  function copy() {
    navigator.clipboard
      .writeText(command.command)
      .then(() => workspace.notify(t('commands.copied')))
      .catch(() => workspace.notify(t('terminal.clipboardFailed'), true));
  }
  return (
    <li className="command-row">
      <div className="command-row-text">
        <h3>
          <bdi>{name}</bdi>
        </h3>
        <code dir="ltr" title={command.command}>
          {command.command}
        </code>
      </div>
      <IconButton label={t('commands.copy', { name })} onClick={copy}>
        <Copy size={14} />
      </IconButton>
      <IconButton
        label={t('commands.edit', { name })}
        onClick={() => workspace.editCommand(command)}
      >
        <Pencil size={14} />
      </IconButton>
      <IconButton label={t('commands.remove', { name })} onClick={onRemove}>
        <Trash2 size={14} />
      </IconButton>
      <button
        type="button"
        className="button button-start"
        disabled={!desktop}
        onClick={() => workspace.runCommand(command)}
      >
        <Play size={12} fill="currentColor" />
        {t('commands.run')}
      </button>
    </li>
  );
}

export default function CommandsPage() {
  const { savedCommands, commandsError, projects, settings } = useWorkspace();
  const [query, setQuery] = useState('');
  const [remove, setRemove] = useState<SavedCommand | null>(null);
  const [removing, setRemoving] = useState(false);
  const nameOf = (id?: string) => projects.find((p) => p.id === id)?.name;
  const shown = savedCommands.filter((c) =>
    commandMatches(c, nameOf(c.projectId), query.trim()),
  );
  // A command whose project is unknown is listed as one of no project.
  const groups = [
    {
      id: '',
      name: t('commands.general'),
      commands: shown.filter((c) => !nameOf(c.projectId)),
    },
    ...projects.map((p) => ({
      id: p.id,
      name: p.name,
      commands: shown.filter((c) => c.projectId === p.id),
    })),
  ].filter((group) => group.commands.length);

  async function confirmRemove() {
    if (!remove) return;
    setRemoving(true);
    try {
      await workspace.removeCommand(remove.id);
      setRemove(null);
    } catch (e) {
      workspace.notify(errorMessage(e), true);
    } finally {
      setRemoving(false);
    }
  }
  const add = (
    <button
      type="button"
      className="button button-primary"
      disabled={!!commandsError}
      onClick={() => workspace.editCommand()}
    >
      <Plus size={16} />
      {t('commands.add')}
    </button>
  );
  return (
    <div className="page-scroll">
      <div className="page-container">
        <header className="page-head">
          <div className="page-title">
            <span className="display-count" aria-hidden="true">
              {savedCommands.length.toString().padStart(2, '0')}
            </span>
            <div>
              <h1>{t('commands.title')}</h1>
              <p>
                {t('commands.intro', {
                  keys: `\u2066${hintKeys(keysFor('palette', settings.keybindings))}\u2069`,
                })}
              </p>
            </div>
          </div>
          {savedCommands.length ? add : null}
        </header>
        {commandsError ? (
          <div className="inline-error" role="alert">
            {commandsError}
          </div>
        ) : null}
        {savedCommands.length ? (
          <div className="project-toolbar">
            <div className="search-input">
              <Search size={15} />
              <input
                aria-label={t('commands.search')}
                placeholder={t('commands.search')}
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
            </div>
          </div>
        ) : null}
        {groups.map((group) => (
          <section className="command-group" key={group.id}>
            <h2>
              <bdi>{group.name}</bdi>
            </h2>
            <ul>
              {group.commands.map((command) => (
                <CommandRow
                  key={command.id}
                  command={command}
                  onRemove={() => setRemove(command)}
                />
              ))}
            </ul>
          </section>
        ))}
        {savedCommands.length && !shown.length ? (
          <div className="empty-state">
            <Search size={26} />
            <p>{t('commands.noMatch')}</p>
          </div>
        ) : null}
        {!savedCommands.length && !commandsError ? (
          <div className="empty-state">
            <Bookmark size={26} />
            <h2>{t('commands.empty')}</h2>
            <p>{t('commands.emptyNote')}</p>
            {add}
          </div>
        ) : null}
        {remove ? (
          <Modal
            title={t('commands.removeTitle')}
            subtitle={remove.name}
            onClose={() => {
              if (!removing) setRemove(null);
            }}
          >
            <div className="confirm-body">
              <code className="command-preview" dir="ltr">
                {remove.command}
              </code>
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
                {t('commands.removeConfirm')}
              </button>
            </div>
          </Modal>
        ) : null}
      </div>
    </div>
  );
}
