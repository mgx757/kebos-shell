import { useEffect, useId, useRef, useState } from 'react';
import { Server, X } from 'lucide-react';
import type { ButtonHTMLAttributes, ReactNode } from 'react';
import type { Shell } from '../types';
import { isSsh, isWsl } from '../types';
import { loadColour } from '../loadColour';
import { t } from '../i18n';

export function IconButton({
  label,
  children,
  className = '',
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & { label: string }) {
  return (
    <button
      type="button"
      className={`icon-button ${className}`}
      aria-label={label}
      title={label}
      {...props}
    >
      {children}
    </button>
  );
}

export function Badge({
  children,
  tone = 'neutral',
}: {
  children: ReactNode;
  tone?: 'neutral' | 'success' | 'accent' | 'warning' | 'danger';
}) {
  return <span className={`badge badge-${tone}`}>{children}</span>;
}

export function Modal({
  title,
  subtitle,
  children,
  onClose,
  wide = false,
}: {
  title: string;
  subtitle?: string;
  children: ReactNode;
  onClose: () => void;
  wide?: boolean;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    const root = ref.current;
    const focusables = () =>
      Array.from(
        root?.querySelectorAll<HTMLElement>(
          'button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex="0"]',
        ) ?? [],
      );
    const firstInput = root?.querySelector<HTMLElement>('input, textarea');
    (firstInput ?? focusables()[0])?.focus();
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.stopPropagation();
        onCloseRef.current();
      }
      if (event.key === 'Tab') {
        const elements = focusables();
        const first = elements[0],
          last = elements[elements.length - 1];
        if (event.shiftKey && document.activeElement === first) {
          event.preventDefault();
          last?.focus();
        } else if (!event.shiftKey && document.activeElement === last) {
          event.preventDefault();
          first?.focus();
        }
      }
    };
    document.addEventListener('keydown', onKey, true);
    return () => {
      document.removeEventListener('keydown', onKey, true);
      previous?.focus();
    };
  }, []);
  return (
    <div
      className="modal-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        className={`modal ${wide ? 'modal-wide' : ''}`}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        ref={ref}
      >
        <header className="modal-heading">
          <div>
            <h2>{title}</h2>
            {subtitle ? <p>{subtitle}</p> : null}
          </div>
          <IconButton label={t('common.closeDialog')} onClick={onClose}>
            <X size={18} />
          </IconButton>
        </header>
        {children}
      </div>
    </div>
  );
}

/** Shell glyph: a prompt chevron for PowerShell, a drive prefix for cmd. */
export function ShellIcon({
  small = false,
  cmd = false,
  shell,
  tint,
}: {
  small?: boolean;
  cmd?: boolean;
  shell?: Shell;
  /** An SSH host's colour tag (0–5). */
  tint?: number;
}) {
  if (shell && isSsh(shell))
    return (
      <span
        className={`shell-icon shell-ssh ${small ? 'shell-small' : ''}`}
        data-tint={tint}
        aria-hidden="true"
      >
        <Server size={small ? 13 : 16} />
      </span>
    );
  const unix = shell === 'git-bash' || (shell ? isWsl(shell) : false);
  const prompt = cmd || shell === 'cmd';
  return (
    <span
      className={`shell-icon ${prompt || unix ? 'shell-cmd' : 'shell-ps'} ${small ? 'shell-small' : ''}`}
      aria-hidden="true"
    >
      {prompt ? (
        <span>C:\</span>
      ) : unix ? (
        <span>$_</span>
      ) : (
        <svg width="16" height="16" viewBox="0 0 20 20" fill="none">
          <path
            d="m4.5 5.5 5 4.5-5 4.5"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
          <path
            d="M11 14.5h5"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
          />
        </svg>
      )}
    </span>
  );
}

/* The OLUZA Shell monogram, outlined from Space Grotesk 700. */
const O_AND_S =
  'M43.264 1.792Q26.368 1.792 16.384-7.488Q6.4-16.768 6.4-34.048V-55.552Q6.4-72.832 16.384-82.112Q26.368-91.392 43.264-91.392Q60.16-91.392 70.144-82.112Q80.128-72.832 80.128-55.552V-34.048Q80.128-16.768 70.144-7.488Q60.16 1.792 43.264 1.792ZM43.264-13.312Q52.736-13.312 57.984-18.816Q63.232-24.32 63.232-33.536V-56.064Q63.232-65.28 57.984-70.784Q52.736-76.288 43.264-76.288Q33.92-76.288 28.608-70.784Q23.296-65.28 23.296-56.064V-33.536Q23.296-24.32 28.608-18.816Q33.92-13.312 43.264-13.312Z M120.08 1.792Q109.712 1.792 101.776-1.92Q93.84-5.632 89.36-12.544Q84.88-19.456 84.88-29.184V-32.768H101.52V-29.184Q101.52-21.12 106.512-17.088Q111.504-13.056 120.08-13.056Q128.784-13.056 133.072-16.512Q137.36-19.968 137.36-25.344Q137.36-29.056 135.248-31.36Q133.136-33.664 129.104-35.136Q125.072-36.608 119.312-37.888L116.368-38.528Q107.152-40.576 100.56-43.712Q93.968-46.848 90.448-51.968Q86.928-57.088 86.928-65.28Q86.928-73.472 90.832-79.296Q94.736-85.12 101.84-88.256Q108.944-91.392 118.544-91.392Q128.144-91.392 135.632-88.128Q143.12-84.864 147.408-78.4Q151.696-71.936 151.696-62.208V-58.368H135.056V-62.208Q135.056-67.328 133.072-70.464Q131.088-73.6 127.376-75.072Q123.664-76.544 118.544-76.544Q110.864-76.544 107.216-73.664Q103.568-70.784 103.568-65.792Q103.568-62.464 105.296-60.16Q107.024-57.856 110.48-56.32Q113.936-54.784 119.312-53.632L122.256-52.992Q131.856-50.944 138.96-47.744Q146.064-44.544 150.032-39.296Q154-34.048 154-25.856Q154-17.664 149.84-11.456Q145.68-5.248 138.064-1.728Q130.448 1.792 120.08 1.792Z';

/**
 * Brand mark. `striped` reproduces the app icon (letters cut by horizontal
 * stripes, amber cursor bar); `solid` is the small-size variant.
 */
export function BrandMark({
  size = 28,
  striped = false,
  tile = true,
}: {
  size?: number;
  striped?: boolean;
  tile?: boolean;
}) {
  const clip = useId().replace(/:/g, '');
  const stripes = [70.6, 82.3, 94, 105.7, 117.4, 129.1];
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 200 200"
      aria-hidden="true"
      className="brand-mark"
    >
      {striped ? (
        <defs>
          <clipPath id={clip}>
            <rect x="0" y="0" width="200" height="66" />
            {stripes.map((y) => (
              <rect key={y} x="0" y={y} width="200" height="7.6" />
            ))}
            <rect x="0" y="140.6" width="200" height="60" />
          </clipPath>
        </defs>
      ) : null}
      {tile ? <rect width="200" height="200" rx="44" fill="#0C0F15" /> : null}
      <g clipPath={striped ? `url(#${clip})` : undefined}>
        <path
          transform="translate(20.95 140.8)"
          d={O_AND_S}
          fill="currentColor"
        />
      </g>
      <rect x="30.44" y="152.8" width="139.12" height="16" fill="#FFB020" />
    </svg>
  );
}

/** Segmented meter — the icon's stripes turned into a gauge. */
export function StripeMeter({
  value,
  segments = 12,
  label,
}: {
  value: number;
  segments?: number;
  label: string;
}) {
  const lit = Math.round((Math.max(0, Math.min(value, 100)) / 100) * segments);
  return (
    <span
      className="stripe-meter"
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(value)}
    >
      {Array.from({ length: segments }, (_, i) => (
        <i
          key={i}
          style={
            i < lit
              ? { background: loadColour((i / (segments - 1)) * 100) }
              : undefined
          }
        />
      ))}
    </span>
  );
}

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="kbd">{children}</kbd>;
}

/** An on/off control. Amber only while on: "this one is current". */
export function Switch({
  label,
  checked,
  disabled,
  onChange,
}: {
  label: string;
  checked: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-label={label}
      aria-checked={checked}
      className={`switch ${checked ? 'on' : ''}`}
      disabled={disabled}
      onClick={() => onChange(!checked)}
    >
      <i />
    </button>
  );
}

/** A number that saves as soon as it is in range, so changes apply live. */
export function NumberSetting({
  id,
  value,
  min,
  max,
  step,
  onSave,
}: {
  id: string;
  value: number;
  min: number;
  max: number;
  step: number;
  onSave: (value: number) => void;
}) {
  const [draft, setDraft] = useState(String(value));
  const [editing, setEditing] = useState(false);
  return (
    <input
      id={id}
      className="setting-number"
      type="number"
      inputMode="numeric"
      min={min}
      max={max}
      step={step}
      value={editing ? draft : value}
      onFocus={() => {
        setDraft(String(value));
        setEditing(true);
      }}
      onChange={(event) => {
        setDraft(event.target.value);
        const next = Number(event.target.value);
        if (Number.isInteger(next) && next >= min && next <= max) onSave(next);
      }}
      onBlur={() => {
        setEditing(false);
        const next = Number(draft);
        // Out of range: the back end's message says what is allowed.
        if (draft !== '' && !(next >= min && next <= max)) onSave(next);
      }}
    />
  );
}
