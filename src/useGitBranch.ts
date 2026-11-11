import { useEffect, useState } from 'react';
import { api } from './api';
import type { BranchInfo, Session } from './types';
import { isSsh, isWsl } from './types';
import { useWorkspace } from './workspace';

/** Cuts a branch name for the tab; the tooltip has the whole name. */
export const TAB_BRANCH_MAX = 16;
export function shortBranch(branch: string) {
  const letters = Array.from(branch);
  return letters.length <= TAB_BRANCH_MAX
    ? branch
    : `${letters.slice(0, TAB_BRANCH_MAX - 1).join('')}…`;
}

/**
 * The Git branch of a tab's folder. It is read again when the folder changes
 * and when a command ends; whether the tree is dirty is asked only for tabs in
 * view (`wantDirty`). Never for SSH or WSL sessions.
 */
export function useGitBranch(
  session: Session,
  wantDirty: boolean,
): BranchInfo | null {
  const { settings, commandStates } = useWorkspace();
  const [info, setInfo] = useState<BranchInfo | null>(null);
  const directory = session.cwd ?? session.directory;
  const enabled =
    settings.showGitBranch && !isSsh(session.shell) && !isWsl(session.shell);
  const command = commandStates[session.id]?.state;
  useEffect(() => {
    if (!enabled || !directory) {
      setInfo(null);
      return;
    }
    let current = true;
    api
      .gitBranch(directory, wantDirty)
      .then((next) => {
        if (!current) return;
        // Keep the last dirty answer while this read didn't ask for one.
        setInfo((previous) =>
          next && next.dirty === null && previous?.root === next.root
            ? { ...next, dirty: previous.dirty }
            : next,
        );
      })
      .catch(() => {
        if (current) setInfo(null);
      });
    return () => {
      current = false;
    };
  }, [enabled, directory, wantDirty, command]);
  return enabled ? info : null;
}
