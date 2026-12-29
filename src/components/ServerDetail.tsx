import {
  ArrowLeft,
  Lock,
  Play,
  RotateCw,
  ScrollText,
  Square,
} from 'lucide-react';
import type { ReactNode } from 'react';
import { formatDateTime, has, t } from '../i18n';
import type { Key } from '../i18n';
import { humanSize } from '../sftpPaths';
import type {
  ServerDetail as Data,
  ServerFactKey,
  ServerTarget,
  ServerVerb,
} from '../types';
import { PartView, targetName } from './serverParts';
import { LogLines } from './ServerLog';

/** A value as the server gave it, made readable where that is safe. */
function factValue(key: ServerFactKey, value: string) {
  if (key === 'memory') return humanSize(Number(value));
  if ((key === 'since' || key === 'created') && /^\d{4}-/.test(value)) {
    const date = new Date(value);
    if (!Number.isNaN(date.getTime())) return formatDateTime(date);
  }
  if (key === 'boot' && has(`server.boot.${value}`))
    return t(`server.boot.${value}` as Key);
  return value;
}

/** One service or container: its facts, its newest log lines, its buttons. */
export default function ServerDetail({
  target,
  data,
  control,
  busy,
  onBack,
  onAct,
  onLog,
}: {
  target: ServerTarget;
  data: Data;
  control: boolean;
  busy: boolean;
  onBack: () => void;
  onAct: (target: ServerTarget, verb: ServerVerb) => void;
  onLog: (target: ServerTarget) => void;
}) {
  const state =
    data.facts.status === 'ready'
      ? (data.facts.items.find((f) => f.key === 'state')?.value ?? '')
      : '';
  const on = /^(active|running)/.test(state);
  const button = (verb: ServerVerb, icon: ReactNode) => (
    <button
      type="button"
      className="button button-secondary"
      disabled={busy}
      onClick={() => onAct(target, verb)}
    >
      {icon}
      {t(`server.verb.${verb}`)}
    </button>
  );
  return (
    <div className="server-stack">
      <div className="server-toolbar server-detail-head">
        <button
          type="button"
          className="button button-quiet server-back"
          onClick={onBack}
        >
          <ArrowLeft size={15} />
          {t('server.backToList')}
        </button>
        <h2>
          <bdi>{targetName(target)}</bdi>
        </h2>
        <div className="page-actions">
          {data.guarded ? (
            <span className="server-locked">
              <Lock size={13} />
              {t('server.guarded')}
            </span>
          ) : control && state ? (
            on ? (
              <>
                {button('restart', <RotateCw size={14} />)}
                {button('stop', <Square size={13} />)}
              </>
            ) : (
              button('start', <Play size={14} />)
            )
          ) : null}
        </div>
      </div>
      <PartView part={data.facts} empty="">
        {(items) => (
          <dl className="server-facts server-facts-wide">
            {items.map((f) => (
              <div key={f.key}>
                <dt>{t(`server.fact.${f.key}`)}</dt>
                <dd>
                  <bdi>{factValue(f.key, f.value)}</bdi>
                </dd>
              </div>
            ))}
          </dl>
        )}
      </PartView>
      <section>
        <div className="server-toolbar">
          <h2 className="block-title">{t('server.lastLines')}</h2>
          <button
            type="button"
            className="button button-quiet"
            onClick={() => onLog(target)}
          >
            <ScrollText size={14} />
            {t('server.logs.follow')}
          </button>
        </div>
        <PartView part={data.logs} empty={t('server.logs.none')}>
          {(lines) => <LogLines lines={lines} short />}
        </PartView>
      </section>
    </div>
  );
}
