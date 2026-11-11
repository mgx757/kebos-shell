import { useState } from 'react';
import { api, errorMessage } from '../api';
import type { PortRefusal, PortRow } from '../types';
import { useWorkspace, workspace } from '../workspace';
import { Modal } from './ui';
import { t } from '../i18n';

export const refusalText = (reason: PortRefusal) =>
  t(`ports.refusal.${reason}`);

/** The confirmation before a process that holds a port is stopped. */
export function StopPortDialog() {
  const { stopPort } = useWorkspace();
  if (!stopPort) return null;
  const { plan, busy, pid, port } = stopPort;
  const name = plan?.process ?? t('ports.unknownProcess');
  return (
    <Modal title={t('ports.stopTitle')} onClose={workspace.cancelStopPort}>
      <div className="confirm-body">
        {plan ? (
          <>
            <p>{t('ports.stopBody', { process: name, pid, port })}</p>
            {plan.refusal ? (
              <div className="inline-error" role="alert">
                {refusalText(plan.refusal)}
              </div>
            ) : plan.children.length ? (
              <>
                <p>{t('ports.children')}</p>
                <ul className="stop-children" dir="ltr">
                  {plan.children.map((child) => (
                    <li key={child.pid}>
                      {child.name} ({child.pid})
                    </li>
                  ))}
                </ul>
              </>
            ) : (
              <p>{t('ports.noChildren')}</p>
            )}
          </>
        ) : (
          <p>…</p>
        )}
      </div>
      <div className="form-footer">
        <button
          className="button button-secondary"
          onClick={workspace.cancelStopPort}
        >
          {t('common.cancel')}
        </button>
        <button
          className="button button-danger"
          disabled={!plan || busy || plan.refusal !== null}
          onClick={() => void workspace.confirmStopPort()}
        >
          {busy ? t('ports.stopping') : t('ports.confirm')}
        </button>
      </div>
    </Modal>
  );
}

/** The palette's "Free a port…": asks for a number, then confirms. */
export function FreePortDialog() {
  const { freePort } = useWorkspace();
  const [text, setText] = useState('');
  const [problem, setProblem] = useState<string | null>(null);
  const [holders, setHolders] = useState<PortRow[]>([]);
  if (!freePort) return null;

  async function find() {
    const port = Number(text.trim());
    if (!/^\d+$/.test(text.trim()) || port < 1 || port > 65535) {
      setProblem(t('ports.freeInvalid'));
      return;
    }
    try {
      const rows = (await api.listPorts()).filter((r) => r.port === port);
      const pids = [...new Set(rows.map((r) => r.pid))];
      if (pids.length === 0) setProblem(t('ports.freeNone', { port }));
      else if (pids.length === 1) {
        setText('');
        setProblem(null);
        void workspace.askStopPort(pids[0], port);
      } else {
        setProblem(null);
        setHolders(rows);
      }
    } catch (error) {
      setProblem(errorMessage(error));
    }
  }
  const close = () => {
    setText('');
    setProblem(null);
    setHolders([]);
    workspace.closeFreePort();
  };
  return (
    <Modal title={t('ports.freeTitle')} onClose={close}>
      <form
        className="confirm-body"
        onSubmit={(event) => {
          event.preventDefault();
          void find();
        }}
      >
        <div className="form-field">
          <label htmlFor="free-port-number">{t('ports.freeLabel')}</label>
          <input
            id="free-port-number"
            className="mono"
            dir="ltr"
            inputMode="numeric"
            value={text}
            onChange={(event) => {
              setText(event.target.value);
              setHolders([]);
            }}
          />
        </div>
        {problem ? (
          <div className="inline-error" role="alert">
            {problem}
          </div>
        ) : null}
        {holders.length ? (
          <>
            <p>{t('ports.freeMany', { port: holders[0].port })}</p>
            <ul className="stop-children" dir="ltr">
              {[...new Map(holders.map((h) => [h.pid, h])).values()].map(
                (h) => (
                  <li key={h.pid}>
                    {h.process ?? t('ports.unknownProcess')} ({h.pid}){' '}
                    <button
                      type="button"
                      className="button button-secondary"
                      onClick={() => {
                        close();
                        void workspace.askStopPort(h.pid, h.port);
                      }}
                    >
                      {t('ports.stop')}
                    </button>
                  </li>
                ),
              )}
            </ul>
          </>
        ) : null}
      </form>
      <div className="form-footer">
        <button className="button button-secondary" onClick={close}>
          {t('common.cancel')}
        </button>
        <button className="button button-primary" onClick={() => void find()}>
          {t('ports.freeFind')}
        </button>
      </div>
    </Modal>
  );
}
