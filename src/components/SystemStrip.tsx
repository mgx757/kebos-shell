import { Cpu, HardDrive, MemoryStick } from 'lucide-react';
import { formatMemory } from '../types';
import { useWorkspace } from '../workspace';
import { t } from '../i18n';
import { StripeMeter } from './ui';

/** The whole computer's CPU, memory and process count. */
export default function SystemStrip() {
  const { resources } = useWorkspace();
  const measured = resources.sampledAt > 0;
  const memoryPercent = resources.totalMemory
    ? (resources.usedMemory / resources.totalMemory) * 100
    : 0;
  return (
    <section className="system-strip" aria-label={t('projects.system.label')}>
      <div className="sys-cell">
        <span className="sys-label">
          <Cpu size={14} />
          {t('status.cpu')}
        </span>
        <span className="sys-value">
          {measured ? resources.cpu.toFixed(1) : '—'}
          <small>%</small>
        </span>
        <StripeMeter
          value={measured ? resources.cpu : 0}
          segments={44}
          label={t('projects.system.cpuUsage')}
        />
      </div>
      <div className="sys-cell">
        <span className="sys-label">
          <MemoryStick size={14} />
          {t('projects.system.memory')}
        </span>
        <span className="sys-value">
          {measured ? formatMemory(resources.usedMemory) : '—'}
          <small>
            {t('projects.system.of', {
              total: measured ? formatMemory(resources.totalMemory) : '—',
            })}
          </small>
        </span>
        <StripeMeter
          value={measured ? memoryPercent : 0}
          segments={44}
          label={t('projects.system.memoryUsage')}
        />
      </div>
      <div className="sys-cell">
        <span className="sys-label">
          <HardDrive size={14} />
          {t('projects.system.processes')}
        </span>
        <span className="sys-value">
          {measured ? resources.processCount : '—'}
        </span>
        <span className="sys-foot">
          {measured
            ? t('projects.system.sampled')
            : t('projects.system.waiting')}
        </span>
      </div>
    </section>
  );
}
