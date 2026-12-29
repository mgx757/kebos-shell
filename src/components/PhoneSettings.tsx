import { useEffect, useState } from 'react';
import { Smartphone, Trash2 } from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import type { PhoneInvite, PhoneStatus, Settings } from '../types';
import { useWorkspace, workspace } from '../workspace';
import { Badge, Switch } from './ui';
import { t } from '../i18n';
import { parseQr } from '../phoneQr';

function when(seconds: number): string {
  return new Date(seconds * 1000).toLocaleString();
}

/** "Phone": the switch, the port, pairing with a QR code, and the paired phones. */
export default function PhoneSettings() {
  const { settings } = useWorkspace();
  const [status, setStatus] = useState<PhoneStatus | null>(null);
  const [invite, setInvite] = useState<PhoneInvite | null>(null);
  const [port, setPort] = useState(String(settings.phonePort));
  const [error, setError] = useState<string | null>(null);
  function save(patch: Partial<Settings>) {
    setError(null);
    workspace
      .saveSettings(patch)
      .then(refresh)
      .catch((e) => setError(errorMessage(e)));
  }
  function refresh() {
    api
      .phoneStatus()
      .then((next) => {
        setStatus(next);
        // The code stops working after two minutes, or once it was used.
        if (!next.pairingUntil) setInvite(null);
      })
      .catch(() => undefined);
  }
  useEffect(() => {
    if (!desktop) return;
    refresh();
    const timer = window.setInterval(refresh, 1500);
    return () => window.clearInterval(timer);
  }, []);
  useEffect(() => setPort(String(settings.phonePort)), [settings.phonePort]);
  async function run(work: () => Promise<unknown>) {
    setError(null);
    try {
      await work();
    } catch (e) {
      setError(errorMessage(e));
    }
    refresh();
  }
  const qr = invite ? parseQr(invite.svg) : null;
  return (
    <section className="settings-block">
      <h2 className="block-title">{t('settings.phone.title')}</h2>
      <div className="settings-list">
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.phone.enabled')}</h3>
            <p>{t('settings.phone.enabledNote')}</p>
          </div>
          <Switch
            label={t('settings.phone.enabled')}
            checked={settings.phoneAccess}
            onChange={(phoneAccess) => save({ phoneAccess })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.phone.port')}</h3>
            <p>{t('settings.phone.portNote')}</p>
          </div>
          <input
            className="input"
            type="number"
            min={1024}
            max={65535}
            dir="ltr"
            aria-label={t('settings.phone.port')}
            value={port}
            onChange={(e) => setPort(e.target.value)}
            onBlur={() => {
              const next = Number(port);
              if (Number.isInteger(next) && next !== settings.phonePort) {
                save({ phonePort: next });
              } else {
                setPort(String(settings.phonePort));
              }
            }}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>
              <Smartphone size={14} />{' '}
              {status?.running
                ? t('settings.phone.running', {
                    port: String(status.port ?? ''),
                  })
                : t('settings.phone.stopped')}
            </h3>
            {status?.fingerprint && (
              <p>
                {t('settings.phone.fingerprint')}:{' '}
                <code dir="ltr">{status.fingerprint}</code>
              </p>
            )}
          </div>
          <button
            type="button"
            className="button button-primary"
            disabled={!status?.running || status.devicesLocked}
            title={
              status?.running ? undefined : t('settings.phone.turnOnFirst')
            }
            onClick={() =>
              void run(async () => setInvite(await api.phoneOpenPairing()))
            }
          >
            {t('settings.phone.pair')}
          </button>
        </div>
        {status?.devicesLocked && (
          <div className="settings-row">
            <p role="alert">{t('settings.phone.locked')}</p>
          </div>
        )}
        {invite && status?.pairingUntil && !status.request && (
          <div className="settings-row settings-stacked">
            <p>{t('settings.phone.pairNote')}</p>
            {qr ? (
              <svg
                role="img"
                aria-label={t('settings.phone.qrLabel')}
                viewBox={`0 0 ${qr.size} ${qr.size}`}
                width={240}
                height={240}
                shapeRendering="crispEdges"
              >
                <rect width={qr.size} height={qr.size} fill="#fff" />
                <path d={qr.path} fill="#000" />
              </svg>
            ) : null}
            <button
              type="button"
              className="button"
              onClick={() => void run(() => api.phoneClosePairing())}
            >
              {t('settings.phone.cancelPairing')}
            </button>
          </div>
        )}
        {status?.request && (
          <div className="settings-row settings-stacked" role="alertdialog">
            <h3>
              {t('settings.phone.requestTitle', { name: status.request.name })}
            </h3>
            <p>{t('settings.phone.requestNote')}</p>
            <p>
              {t('settings.phone.code')}:{' '}
              <code dir="ltr">{status.request.code}</code>
            </p>
            <div className="mcp-connect">
              <button
                type="button"
                className="button button-primary"
                onClick={() => void run(() => api.phoneAllow())}
              >
                {t('settings.phone.allow')}
              </button>
              <button
                type="button"
                className="button"
                onClick={() => void run(() => api.phoneDeny())}
              >
                {t('settings.phone.deny')}
              </button>
            </div>
          </div>
        )}
        <div className="settings-row settings-stacked">
          <h3>{t('settings.phone.devices')}</h3>
          <p>{t('settings.phone.actionsNote')}</p>
          <p>{t('settings.phone.approvalsNote')}</p>
          <p>{t('settings.phone.viewTerminalNote')}</p>
          <p>{t('settings.phone.writeTerminalNote')}</p>
          <p>{t('settings.phone.createTerminalNote')}</p>
          {status && status.devices.length === 0 && (
            <p>{t('settings.phone.none')}</p>
          )}
          {status?.devices.map((device) => (
            <div key={device.id} className="settings-control">
              <div>
                <strong>{device.name}</strong>{' '}
                <Badge>{device.tiers.join(', ')}</Badge>
                <p>
                  {t('settings.phone.pairedAt', {
                    when: when(device.pairedAt),
                  })}
                  {' · '}
                  {device.lastSeen
                    ? t('settings.phone.lastSeen', {
                        when: when(device.lastSeen),
                      })
                    : t('settings.phone.neverSeen')}
                </p>
              </div>
              <Switch
                label={t('settings.phone.actions', { name: device.name })}
                checked={device.tiers.includes('actions')}
                onChange={(allowed) =>
                  void run(() => api.phoneSetActions(device.id, allowed))
                }
              />
              <Switch
                label={t('settings.phone.approvals', { name: device.name })}
                checked={device.tiers.includes('approvals')}
                onChange={(allowed) =>
                  void run(() => api.phoneSetApprovals(device.id, allowed))
                }
              />
              <Switch
                label={t('settings.phone.viewTerminal', { name: device.name })}
                checked={device.tiers.includes('terminal')}
                onChange={(allowed) =>
                  void run(() => api.phoneSetTerminalView(device.id, allowed))
                }
              />
              <Switch
                label={t('settings.phone.writeTerminal', { name: device.name })}
                checked={device.tiers.includes('terminalWrite')}
                disabled={!device.tiers.includes('terminal')}
                onChange={(allowed) =>
                  void run(() => api.phoneSetTerminalWrite(device.id, allowed))
                }
              />
              <Switch
                label={t('settings.phone.createTerminal', {
                  name: device.name,
                })}
                checked={device.tiers.includes('terminalCreate')}
                disabled={!device.tiers.includes('terminalWrite')}
                onChange={(allowed) =>
                  void run(() => api.phoneSetTerminalCreate(device.id, allowed))
                }
              />
              <button
                type="button"
                className="button"
                aria-label={t('settings.phone.revoke', { name: device.name })}
                onClick={() =>
                  void run(async () => {
                    await api.phoneRevoke(device.id);
                    workspace.notify(t('settings.phone.removed'));
                  })
                }
              >
                <Trash2 size={14} />
              </button>
            </div>
          ))}
        </div>
        {error && (
          <div className="settings-row">
            <p role="alert">{error}</p>
          </div>
        )}
      </div>
    </section>
  );
}
