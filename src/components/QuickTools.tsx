import { useMemo, useState } from 'react';
import { Copy } from 'lucide-react';
import { formatDateTime, t } from '../i18n';
import { TOOLS, read, suggestTool } from '../quickTools';
import type { Reading, Tool } from '../quickTools';
import { useWorkspace, workspace } from '../workspace';
import { IconButton, Modal } from './ui';

function Output({ label, text }: { label: string; text: string }) {
  function copy() {
    navigator.clipboard
      .writeText(text)
      .then(() => workspace.notify(t('terminal.copied')))
      .catch(() => workspace.notify(t('terminal.clipboardFailed'), true));
  }
  return (
    <section className="tool-output" aria-label={label}>
      <header>
        <h3>{label}</h3>
        <IconButton label={t('tools.copy', { name: label })} onClick={copy}>
          <Copy size={14} />
        </IconButton>
      </header>
      <pre dir="ltr">{text}</pre>
    </section>
  );
}

function Result({ reading }: { reading: Reading }) {
  if (reading.kind === 'problem')
    return (
      <p className="tool-problem" role="status">
        {t(`tools.problems.${reading.problem}`, { bytes: reading.bytes ?? 0 })}
      </p>
    );
  if (reading.kind === 'text')
    return <Output label={t('tools.result')} text={reading.text} />;
  if (reading.kind === 'time') {
    const { time } = reading;
    return (
      <>
        <p className="tool-local">{formatDateTime(time.date)}</p>
        <Output label={t('tools.utc')} text={time.iso} />
        <Output label={t('tools.seconds')} text={time.seconds} />
        <Output label={t('tools.milliseconds')} text={time.milliseconds} />
      </>
    );
  }
  const { jwt } = reading;
  const expired = jwt.times.some(
    (time) => time.claim === 'exp' && time.date.getTime() <= Date.now(),
  );
  return (
    <>
      <p className="tool-problem">{t('tools.notVerified')}</p>
      {jwt.times.length ? (
        <dl className="tool-times">
          {jwt.times.map(({ claim, date }) => (
            <div key={claim}>
              <dt>
                {t(
                  claim === 'exp' && expired
                    ? 'tools.claims.expired'
                    : `tools.claims.${claim}`,
                )}
              </dt>
              <dd className={claim === 'exp' && expired ? 'expired' : ''}>
                {formatDateTime(date)}
              </dd>
            </div>
          ))}
        </dl>
      ) : null}
      <Output label={t('tools.payload')} text={jwt.payload} />
      <Output label={t('tools.header')} text={jwt.header} />
    </>
  );
}

function ToolsDialog({ initial }: { initial: string }) {
  const [text, setText] = useState(initial);
  // Follows the text until the user picks a tool.
  const [picked, setPicked] = useState<Tool | null>(null);
  const suggested = useMemo(() => suggestTool(text), [text]);
  const tool = picked ?? suggested ?? 'json';
  const reading = useMemo(() => read(tool, text), [tool, text]);
  return (
    <Modal
      title={t('tools.title')}
      subtitle={t('tools.subtitle')}
      onClose={workspace.closeTools}
      wide
    >
      <div className="project-form tools-dialog">
        <div className="segmented" role="group" aria-label={t('tools.choose')}>
          {TOOLS.map((id) => (
            <button
              key={id}
              type="button"
              className={tool === id ? 'selected' : ''}
              aria-pressed={tool === id}
              onClick={() => setPicked(id)}
            >
              {t(`tools.names.${id}`)}
            </button>
          ))}
        </div>
        <div className="form-field">
          <label htmlFor="tools-text">{t('tools.text')}</label>
          <textarea
            id="tools-text"
            className="mono"
            dir="ltr"
            rows={4}
            spellCheck={false}
            value={text}
            onChange={(e) => setText(e.target.value)}
          />
        </div>
        <Result reading={reading} />
      </div>
    </Modal>
  );
}

/** Opens from a terminal's selection menu and the command palette. */
export default function QuickTools() {
  const { toolsText } = useWorkspace();
  return toolsText === null ? null : <ToolsDialog initial={toolsText} />;
}
