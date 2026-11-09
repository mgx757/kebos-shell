import { Check, X } from 'lucide-react';
import type { Session } from '../types';
import { useWorkspace } from '../workspace';
import { t } from '../i18n';

/** The status of a session's command, shown before its name in the tab and the
 * panel header: a ring while it is busy, an amber dot when it went idle out of
 * sight and probably waits for the user, then a check or a cross. */
export default function CommandMark({ session }: { session: Session }) {
  const { commandStates, settings, attention } = useWorkspace();
  const mark = commandStates[session.id];
  // A "!" hides every other mark.
  if (
    !mark ||
    !settings.commandStatus ||
    session.status !== 'running' ||
    attention[session.id] !== undefined
  )
    return null;
  let label: string;
  let kind: string;
  let icon = null;
  if (mark.state === 'running') {
    label = t('command.running');
    kind = 'running';
  } else if (mark.state === 'waiting') {
    label = t('command.waiting');
    kind = 'waiting';
    icon = <Check size={11} strokeWidth={3} aria-hidden="true" />;
  } else if (mark.state === 'failed') {
    label = t('command.failed', { code: mark.code });
    kind = 'failed';
    icon = <X size={11} strokeWidth={3} aria-hidden="true" />;
  } else if (mark.state === 'success') {
    label = mark.code === null ? t('command.finished') : t('command.succeeded');
    kind = mark.code === null ? 'finished' : 'success';
    icon = <Check size={11} strokeWidth={3} aria-hidden="true" />;
  } else {
    return null;
  }
  return (
    <span
      role="img"
      aria-label={label}
      title={label}
      className={`command-mark command-${kind}`}
      data-command-state={mark.state}
    >
      {icon}
    </span>
  );
}
