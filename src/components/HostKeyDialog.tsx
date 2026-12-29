import { ShieldAlert, ShieldCheck } from 'lucide-react';
import { t } from '../i18n';
import { useWorkspace, workspace } from '../workspace';
import { Modal } from './ui';

/**
 * Before the first connection to a host: its key's fingerprint, to compare
 * with the one the server's owner gives, and Trust. A key that differs from
 * the one known is a warning with no way to trust it here.
 */
export default function HostKeyDialog() {
  const { hostCheck, hosts } = useWorkspace();
  if (!hostCheck) return null;
  const { hostId, check } = hostCheck;
  if (check.status !== 'unknown' && check.status !== 'changed') return null;
  const host = hosts.find((h) => h.id === hostId);
  const name = host ? `${host.user}@${host.host}:${host.port}` : hostId;
  const changed = check.status === 'changed';
  const [first] = check.keys;
  return (
    <Modal
      title={changed ? t('hosts.trust.changedTitle') : t('hosts.trust.title')}
      subtitle={changed ? t('hosts.trust.changedNote') : t('hosts.trust.note')}
      onClose={() => workspace.dismissHostCheck()}
    >
      <div className={`host-key ${changed ? 'host-key-changed' : ''}`}>
        <p className="host-key-name">
          {changed ? <ShieldAlert size={16} /> : <ShieldCheck size={16} />}
          <bdi dir="ltr">{name}</bdi>
        </p>
        <dl>
          {check.keys.map((key) => (
            <div key={key.keyType}>
              <dt dir="ltr">{key.keyType}</dt>
              <dd dir="ltr">
                <code>{key.fingerprint}</code>
              </dd>
            </div>
          ))}
        </dl>
        {changed ? (
          <p className="host-key-howto">
            {t('hosts.trust.changedHowTo')}{' '}
            <code dir="ltr">
              ssh-keygen -R{' '}
              {host && host.port !== 22
                ? `"[${host.host}]:${host.port}"`
                : (host?.host ?? '')}
            </code>
          </p>
        ) : null}
        <div className="form-footer">
          <button
            type="button"
            className="button button-secondary"
            autoFocus
            onClick={() => workspace.dismissHostCheck()}
          >
            {t('common.cancel')}
          </button>
          {!changed && first ? (
            <button
              type="button"
              className="button button-primary"
              onClick={() =>
                void workspace.trustHostAndConnect(
                  hostId,
                  first.keyType,
                  first.key,
                )
              }
            >
              {hostCheck.connect
                ? t('hosts.trust.trust')
                : t('hosts.trust.trustOnly')}
            </button>
          ) : null}
        </div>
      </div>
    </Modal>
  );
}
