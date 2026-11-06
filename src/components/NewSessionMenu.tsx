import { useEffect, useRef, useState } from 'react';
import {
  Check,
  Columns2,
  Grid2X2,
  LoaderCircle,
  PanelTop,
  Shield,
  ShieldCheck,
} from 'lucide-react';
import { desktop } from '../api';
import { workspace, useWorkspace } from '../workspace';
import type { Layout, Permission, Shell } from '../types';
import { shellLabel } from '../types';
import { Kbd, ShellIcon } from './ui';

export default function NewSessionMenu({ onClose }: { onClose: () => void }) {
  const { layout, creating, info, settings } = useWorkspace();
  const [shell, setShell] = useState<Shell>(settings.defaultShell);
  const [permission, setPermission] = useState<Permission>('user');
  const [menuLeft, setMenuLeft] = useState(80);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const position = () => {
      const anchor = ref.current?.parentElement?.getBoundingClientRect();
      setMenuLeft(
        Math.max(80, Math.min(anchor?.left ?? 80, window.innerWidth - 340)),
      );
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
    { value: 1, label: 'Single panel', icon: PanelTop },
    { value: 2, label: 'Split 2', icon: Columns2 },
    { value: 4, label: 'Split 4', icon: Grid2X2 },
  ];
  const shells: { value: Shell; title: string; detail: string }[] = [
    {
      value: 'powershell',
      title: 'PowerShell',
      detail: 'Windows PowerShell 5.1',
    },
    { value: 'cmd', title: 'Command Prompt', detail: 'Windows command processor' },
  ];
  return (
    <div
      className="session-menu"
      style={{ left: menuLeft }}
      ref={ref}
      role="dialog"
      aria-label="New session"
    >
      <div className="menu-group">
        <h3 className="menu-label">Shell</h3>
        <div className="shell-cards">
          {shells.map((item) => (
            <button
              key={item.value}
              className={`shell-card ${shell === item.value ? 'chosen' : ''}`}
              aria-pressed={shell === item.value}
              onClick={() => setShell(item.value)}
            >
              <ShellIcon cmd={item.value === 'cmd'} />
              <strong>{item.title}</strong>
              <small>{item.detail}</small>
              {shell === item.value ? (
                <span className="card-check">
                  <Check size={12} strokeWidth={3} />
                </span>
              ) : null}
            </button>
          ))}
        </div>
      </div>
      <div className="menu-group">
        <h3 className="menu-label">Run as</h3>
        <div className="permission-list">
          <button
            className={`permission-row ${permission === 'user' ? 'chosen' : ''}`}
            aria-pressed={permission === 'user'}
            onClick={() => setPermission('user')}
          >
            <ShieldCheck size={16} />
            <span>
              {info?.elevated ? 'Inherited administrator' : 'User'}
              <small>
                {info?.elevated
                  ? 'App was launched elevated'
                  : 'Current Windows account'}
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
              Administrator<small>Windows UAC approval required</small>
            </span>
            <i className="radio" />
          </button>
        </div>
      </div>
      <div className="menu-group menu-group-row">
        <h3 className="menu-label">Layout</h3>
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
            ? 'Create administrator session'
            : 'Create session'}
        </button>
        {desktop ? (
          <span className="menu-hint">
            <Kbd>Ctrl Shift T</Kbd> opens {shellLabel(settings.defaultShell)}{' '}
            directly
          </span>
        ) : (
          <span className="menu-hint">Available in the Windows desktop app</span>
        )}
      </div>
    </div>
  );
}
