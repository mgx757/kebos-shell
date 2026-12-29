import type { ReactNode } from 'react';
import { ChevronLeft, Lock, Play, RotateCw, Square } from 'lucide-react';
import { t } from '../i18n';
import { shortUnit } from '../serverView';
import type { Health } from '../serverView';
import type { ServerPart, ServerTarget, ServerVerb } from '../types';
import { Badge, IconButton } from './ui';

const TONES = {
  running: 'success',
  failed: 'danger',
  busy: 'warning',
  stopped: 'neutral',
} as const;

export const targetName = (target: ServerTarget) =>
  target.kind === 'service' ? shortUnit(target.name) : target.name;

export function State({ health, detail }: { health: Health; detail?: string }) {
  return (
    <span title={detail}>
      <Badge tone={TONES[health]}>
        <i />
        {t(`server.state.${health}`)}
      </Badge>
    </span>
  );
}

/** A table, a note that it is empty, or why this server doesn't have it. */
export function PartView<T>({
  part,
  empty,
  children,
}: {
  part: ServerPart<T>;
  empty: string;
  children: (items: T[]) => ReactNode;
}) {
  if (part.status === 'unavailable')
    return (
      <div className="empty-state compact">
        <h2>{t('server.unavailable')}</h2>
        {part.reason ? (
          <p>
            <bdi dir="ltr">{part.reason}</bdi>
          </p>
        ) : null}
      </div>
    );
  if (!part.items.length) return <p className="server-empty">{empty}</p>;
  return <>{children(part.items)}</>;
}

/** Start or stop, restart, and the log of one service or container. */
export function RowActions({
  target,
  on,
  control,
  guarded = false,
  busy,
  onAct,
  onOpen,
}: {
  target: ServerTarget;
  on: boolean;
  control: boolean;
  guarded?: boolean;
  busy: boolean;
  onAct: (target: ServerTarget, verb: ServerVerb) => void;
  onOpen: (target: ServerTarget) => void;
}) {
  const name = targetName(target);
  const button = (verb: ServerVerb, icon: ReactNode) => (
    <IconButton
      label={t(`server.act.${verb}`, { name })}
      disabled={busy}
      onClick={() => onAct(target, verb)}
    >
      {icon}
    </IconButton>
  );
  return (
    <div className="row-actions">
      {guarded ? (
        <span className="server-guarded" title={t('server.guarded')}>
          <Lock size={14} role="img" aria-label={t('server.guarded')} />
        </span>
      ) : control ? (
        <>
          {on ? (
            <>
              {button('restart', <RotateCw size={15} />)}
              {button('stop', <Square size={14} />)}
            </>
          ) : (
            button('start', <Play size={15} />)
          )}
        </>
      ) : null}
      <IconButton
        label={t('server.details', { name })}
        onClick={() => onOpen(target)}
      >
        <ChevronLeft size={16} className="server-open" />
      </IconButton>
    </div>
  );
}
