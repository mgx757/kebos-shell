import { useEffect, useRef, useState } from 'react';
import {
  Check,
  Columns2,
  Grid2X2,
  LoaderCircle,
  PanelTop,
  Pin,
  Shield,
  ShieldCheck,
} from 'lucide-react';
import { desktop } from '../api';
import { workspace, useWorkspace } from '../workspace';
import type { Layout, Permission, Shell } from '../types';
import { isSsh, shellChoices, shellDetail, shellLabel } from '../types';
import { Kbd, ShellIcon } from './ui';
import { t } from '../i18n';
import { hintKeys, keysFor } from '../keybindings';

export default function NewSessionMenu({ onClose }: { onClose: () => void }) {
  const { layout, creating, info, settings, shells, hosts } = useWorkspace();
  const [shell, setShell] = useState<Shell>(settings.defaultShell);
  const [permission, setPermission] = useState<Permission>('user');
  const [menuStart, setMenuStart] = useState(80);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => workspace.refreshShells(), []);
  useEffect(() => {
    const position = () => {
      const anchor = ref.current?.parentElement?.getBoundingClientRect();
      // Measured from the inline start: the right edge in right-to-left.
      const rtl = document.documentElement.dir === 'rtl';
      const start = anchor
        ? rtl
          ? window.innerWidth - anchor.right
          : anchor.left
        : 80;
      setMenuStart(Math.max(80, Math.min(start, window.innerWidth - 340)));
    };
    position();
    window.addEventListener('resize', position);
    const click = (event: PointerEvent) => {
      if (
        !ref.current?.contains(event.target as Node) &&
        !(event.target as Element).closest('[data-session-toggle]')
      )
        onClose();
    };
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }
    };
    document.addEventListener('pointerdown', click);
    document.addEventListener('keydown', key, true);
    ref.current?.querySelector<HTMLButtonElement>('button')?.focus();
    return () => {
      document.removeEventListener('pointerdown', click);
      document.removeEventListener('keydown', key, true);
      window.removeEventListener('resize', position);
    };
  }, [onClose]);
  const layouts: { value: Layout; label: string; icon: typeof PanelTop }[] = [
    { value: 1, label: t('layout.single'), icon: PanelTop },
    { value: 2, label: t('layout.split2'), icon: Columns2 },
    { value: 4, label: t('layout.split4'), icon: Grid2X2 },
  ];
  return (
    <div
      className="session-menu"
      style={{ insetInlineStart: menuStart }}
      ref={ref}
      role="dialog"
      aria-label={t('newSession.label')}
    >
      <div className="menu-group">
        <h3 className="menu-label">{t('newSession.shell')}</h3>
        <div className="shell-list">
          {shellChoices(
            shells,
            undefined,
            settings.showToolWslDistributions,
          ).map((item) => (
            <button
              key={item.id}
              className={`shell-row ${shell === item.id ? 'chosen' : ''}`}
              aria-pressed={shell === item.id}
              disabled={!item.available}
              onClick={() => setShell(item.id)}
            >
              <ShellIcon small shell={item.id} />
              <span className="shell-row-text">
                <strong>{item.label}</strong>
                <small>
                  {item.available
                    ? shellDetail(item.id)
                    : t('newSession.notInstalled')}
                </small>
              </span>
              {shell === item.id ? (
                <span className="row-check">
                  <Check size={12} strokeWidth={3} />
                </span>
              ) : null}
            </button>
          ))}
        </div>
      </div>
      {desktop ? (
        <div className="menu-group">
          <h3 className="menu-label">{t('newSession.ssh')}</h3>
          <div className="host-menu">
            {hosts.map((host) => (
              <button
                key={host.id}
                className="host-menu-row"
                disabled={creating}
                onClick={() => {
                  void workspace.connectHost(host.id);
                  onClose();
                }}
              >
                <ShellIcon
                  small
                  shell={`ssh:${host.id}`}
                  tint={host.groupColor}
                />
                <strong>{host.name}</strong>
                <small dir="ltr">{`${host.user}@${host.host}:${host.port}`}</small>
              </button>
            ))}
            <button
              className="host-menu-row host-menu-manage"
              onClick={() => {
                workspace.navigate('hosts');
                onClose();
              }}
            >
              {t('newSession.manageHosts')}
            </button>
          </div>
        </div>
      ) : null}
      <div className="menu-group">
        <h3 className="menu-label">{t('newSession.runAs')}</h3>
        <div className="permission-list">
          <button
            className={`permission-row ${permission === 'user' ? 'chosen' : ''}`}
            aria-pressed={permission === 'user'}
            onClick={() => setPermission('user')}
          >
            <ShieldCheck size={16} />
            <span>
              {info?.elevated
                ? t('permission.inherited')
                : t('permission.user')}
              <small>
                {info?.elevated
                  ? t('newSession.launchedElevated')
                  : t('newSession.currentAccount')}
              </small>
            </span>
            <i className="radio" />
          </button>
          <button
            className={`permission-row admin ${permission === 'administrator' ? 'chosen' : ''}`}
            aria-pressed={permission === 'administrator'}
            onClick={() => setPermission('administrator')}
          >
            <Shield size={16} />
            <span>
              {t('permission.administrator')}
              <small>{t('newSession.uacRequired')}</small>
            </span>
            <i className="radio" />
          </button>
        </div>
      </div>
      <div className="menu-group menu-group-row">
        <h3 className="menu-label">{t('newSession.layout')}</h3>
        <div className="layout-options">
          {layouts.map((item) => (
            <button
              key={item.value}
              title={item.label}
              aria-label={item.label}
              aria-pressed={layout === item.value}
              className={layout === item.value ? 'selected' : ''}
              onClick={() => workspace.setLayout(item.value)}
            >
              <item.icon size={17} />
            </button>
          ))}
        </div>
      </div>
      <div className="menu-action">
        <button
          className={`button ${permission === 'administrator' ? 'button-hazard' : 'button-primary'}`}
          disabled={creating || !desktop}
          onClick={() => {
            void workspace.createSession(shell, undefined, permission);
            onClose();
          }}
        >
          {creating ? <LoaderCircle size={14} className="spin" /> : null}
          {permission === 'administrator'
            ? t('newSession.createAdministrator')
            : t('newSession.create')}
        </button>
        {permission === 'user' && !isSsh(shell) ? (
          <button
            className="button button-secondary"
            disabled={creating || !desktop}
            onClick={() => {
              void workspace.createPinnedSession(shell);
              onClose();
            }}
          >
            <Pin size={14} />
            {t('newSession.createPinned')}
          </button>
        ) : null}
        {desktop ? (
          <span className="menu-hint">
            <Kbd>{hintKeys(keysFor('newSession', settings.keybindings))}</Kbd>{' '}
            {t('newSession.shortcutHint', {
              shell: shellLabel(settings.defaultShell),
            })}
          </span>
        ) : (
          <span className="menu-hint">{t('newSession.desktopOnly')}</span>
        )}
      </div>
    </div>
  );
}
