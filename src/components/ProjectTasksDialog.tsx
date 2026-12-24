import { useEffect, useState } from 'react';
import { ListChecks, LoaderCircle, Play } from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import { t } from '../i18n';
import type { Project, TaskGroup } from '../types';
import { workspace } from '../workspace';
import { Modal } from './ui';

/** A project's scripts and targets. One press runs one in a tab. */
export function TasksDialog({
  project,
  onClose,
}: {
  project: Project;
  onClose: () => void;
}) {
  const [groups, setGroups] = useState<TaskGroup[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    api
      .listProjectTasks(project.id)
      .then((found) => current && setGroups(found))
      .catch((e) => current && setError(errorMessage(e)));
    return () => {
      current = false;
    };
  }, [project.id]);
  return (
    <Modal
      title={t('projects.tasks.title')}
      subtitle={project.name}
      onClose={onClose}
    >
      <div className="tasks-dialog">
        {error ? (
          <div className="inline-error" role="alert">
            {error}
          </div>
        ) : !groups ? (
          <LoaderCircle size={18} className="spin" />
        ) : groups.length ? (
          <>
            {groups.map((group) => (
              <section key={group.source}>
                <h3 dir="ltr">{group.source}</h3>
                <ul>
                  {group.tasks.map((task) => (
                    <li key={task.name}>
                      <button
                        type="button"
                        aria-label={t('projects.tasks.run', {
                          command: task.command,
                        })}
                        disabled={!desktop}
                        onClick={() => {
                          // Closed first: the tab's terminal takes the focus.
                          onClose();
                          void workspace.runLine(
                            project.id,
                            task.command,
                            task.command,
                          );
                        }}
                      >
                        <Play size={11} fill="currentColor" />
                        <bdi dir="ltr">{task.name}</bdi>
                        <code dir="auto" title={task.detail || task.command}>
                          {task.detail || task.command}
                        </code>
                      </button>
                    </li>
                  ))}
                </ul>
              </section>
            ))}
            <p className="tasks-note">
              {t(
                project.env.some((v) => v.secret)
                  ? 'projects.tasks.noteSecrets'
                  : 'projects.tasks.note',
              )}
            </p>
          </>
        ) : (
          <div className="empty-state">
            <ListChecks size={24} />
            <h2>{t('projects.tasks.empty')}</h2>
            <p>{t('projects.tasks.emptyNote')}</p>
          </div>
        )}
      </div>
    </Modal>
  );
}
