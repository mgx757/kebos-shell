import { useEffect, useState } from 'react';
import { RotateCw, X } from 'lucide-react';
import { api, errorMessage } from '../api';
import { formatMemory } from '../types';
import type { HistorySample, Session } from '../types';
import { workspace } from '../workspace';
import { t } from '../i18n';

const HISTORY_W = 120;
const HISTORY_H = 28;

function linePoints(values: number[], max: number): string {
  const step = HISTORY_W / Math.max(values.length - 1, 1);
  return values
    .map((v, i) => {
      const y = HISTORY_H - 2 - (max > 0 ? (v / max) * (HISTORY_H - 4) : 0);
      return `${(i * step).toFixed(1)},${y.toFixed(1)}`;
    })
    .join(' ');
}

/** CPU and memory of the last 10 minutes; hovering shows the value there. */
export function UsageSparkline({
  projectId,
  sampledAt,
}: {
  projectId: string;
  sampledAt: number;
}) {
  const [samples, setSamples] = useState<HistorySample[]>([]);
  const [hover, setHover] = useState<number | null>(null);
  useEffect(() => {
    let current = true;
    api
      .getProjectHistory(projectId)
      .then((history) => current && setSamples(history))
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [projectId, sampledAt]);
  if (samples.length < 2) return null;
  const cpu = samples.map((s) => s.cpu);
  const memory = samples.map((s) => s.memory);
  const cpuPeak = Math.max(...cpu);
  const memoryPeak = Math.max(...memory);
  const at = hover === null ? samples.length - 1 : hover;
  const point = samples[at];
  const secondsAgo = (samples.length - 1 - at) * 2;
  const x = (at * HISTORY_W) / Math.max(samples.length - 1, 1);
  const label = t('usage.readout', {
    when:
      secondsAgo === 0
        ? t('usage.now')
        : t('usage.secondsAgo', { seconds: secondsAgo }),
    cpu: point.cpu.toFixed(1),
    memory: formatMemory(point.memory),
    cpuPeak: cpuPeak.toFixed(1),
    memoryPeak: formatMemory(memoryPeak),
  });
  return (
    <div className="usage-history" title={label}>
      <svg
        viewBox={`0 0 ${HISTORY_W} ${HISTORY_H}`}
        width={HISTORY_W}
        height={HISTORY_H}
        role="img"
        aria-label={t('usage.label', { readout: label })}
        onMouseMove={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
          // The chart stays left to right, oldest first, in every language.
          const ratio = (event.clientX - box.left) / box.width;
          setHover(
            Math.min(
              samples.length - 1,
              Math.max(0, Math.round(ratio * (samples.length - 1))),
            ),
          );
        }}
        onMouseLeave={() => setHover(null)}
      >
        <polyline
          className="spark-memory"
          points={linePoints(memory, memoryPeak)}
        />
        <polyline
          className="spark-cpu"
          points={linePoints(cpu, Math.max(cpuPeak, 1))}
        />
        {hover === null ? null : (
          <line className="spark-cursor" x1={x} x2={x} y1={0} y2={HISTORY_H} />
        )}
      </svg>
      <span className="usage-readout">{label}</span>
    </div>
  );
}

/** A button, not a link: with no `href`, a middle click or the context menu
 * can't make the WebView open the address itself. */
export function PortLink({ port }: { port: number }) {
  const url = `http://localhost:${port}`;
  return (
    <button
      type="button"
      className="link-button"
      dir="ltr"
      title={url}
      onClick={() => {
        api
          .openUrl(url)
          .catch((error) => workspace.notify(errorMessage(error), true));
      }}
    >
      localhost:{port}
    </button>
  );
}

export function RestartNotice({ session }: { session: Session }) {
  const [now, setNow] = useState(() => Date.now());
  const waiting = session.restartState === 'waiting';
  useEffect(() => {
    if (!waiting) return;
    const timer = setInterval(() => setNow(Date.now()), 250);
    return () => clearInterval(timer);
  }, [waiting]);
  if (waiting) {
    const seconds = Math.max(
      0,
      Math.ceil(((session.restartAt ?? now) - now) / 1000),
    );
    return (
      <div className="restart-note restart-waiting" role="status">
        <RotateCw size={13} />
        {t('restart.waiting', { seconds })}
        {session.exitCode != null
          ? t('restart.exited', { code: session.exitCode })
          : ''}
      </div>
    );
  }
  if (session.restartState === 'gave-up')
    return (
      <div className="restart-note restart-gave-up" role="status">
        <X size={13} />
        {t('restart.gaveUp', { count: session.restartCount })}
        {session.exitCode != null
          ? t('restart.lastCode', { code: session.exitCode })
          : ''}
      </div>
    );
  if (session.restartCount > 0 && session.status === 'running')
    return (
      <div className="restart-note">
        <RotateCw size={13} />
        {t('restart.restarted', { attempt: session.restartCount, of: 3 })}
      </div>
    );
  return null;
}
