import type { Session } from './types';
import { useWorkspace } from './workspace';
import { tabDot } from './tabMark';
import type { TabDot } from './tabMark';
import { t } from './i18n';

/** A session's dot kind (`ended` for a session that is no longer running)
 * with its tooltip and accessible name. */
export function useTabDot(session: Session): {
  dot: TabDot | 'ended';
  label: string;
} {
  const { commandStates, finishedUnseen, settings, attention } = useWorkspace();
  if (session.status !== 'running') {
    return {
      dot: 'ended',
      label:
        session.exitCode === null
          ? t('tabDot.ended')
          : t('tabDot.endedCode', { code: session.exitCode }),
    };
  }
  const text = attention[session.id];
  const command = settings.commandStatus
    ? commandStates[session.id]?.state
    : undefined;
  const dot = tabDot(
    text !== undefined,
    command,
    finishedUnseen[session.id] === true,
  );
  const label =
    dot === 'attention'
      ? t('tabDot.asked', { text: text ?? '' })
      : t(
          `tabDot.${dot === 'working' ? 'working' : dot === 'finished' ? 'finished' : 'idle'}`,
        );
  return { dot, label };
}
