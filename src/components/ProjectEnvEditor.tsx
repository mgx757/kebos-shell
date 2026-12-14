import { useEffect, useState } from 'react';
import { open } from '@tauri-apps/plugin-dialog';
import { FolderOpen, X } from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import type { ImportedVar, EnvVar } from '../types';
import { IconButton, Switch } from './ui';
import { t } from '../i18n';

/** A row of the Environment section; `key` survives renames while typing. */
export type EnvRow = EnvVar & { key: string; replacing: boolean };

export function EnvironmentRow({
  row,
  disabled,
  onChange,
  onRemove,
}: {
  row: EnvRow;
  disabled: boolean;
  onChange: (patch: Partial<EnvRow>) => void;
  onRemove: () => void;
}) {
  const label = row.name.trim() || t('env.variable');
  const stored = row.secret && row.isSet && !row.replacing;
  return (
    <div className="env-row">
      <input
        aria-label={t('env.name')}
        className="mono"
        dir="ltr"
        value={row.name}
        maxLength={255}
        spellCheck={false}
        placeholder="NAME"
        disabled={disabled}
        onChange={(event) => onChange({ name: event.target.value })}
      />
      {stored ? (
        <div className="env-stored">
          <span>•••••• {t('env.set')}</span>
          <button
            type="button"
            className="link-button"
            disabled={disabled}
            onClick={() => onChange({ replacing: true, value: '' })}
          >
            {t('env.replace')}
          </button>
        </div>
      ) : (
        <input
          aria-label={t('env.value', { name: label })}
          className="mono"
          dir="ltr"
          type={row.secret ? 'password' : 'text'}
          autoComplete="off"
          spellCheck={false}
          value={row.value ?? ''}
          placeholder={t('env.valuePlaceholder')}
          disabled={disabled}
          onChange={(event) => onChange({ value: event.target.value })}
        />
      )}
      <Switch
        label={t('env.secret', { name: label })}
        checked={row.secret}
        disabled={disabled}
        onChange={(secret) =>
          // A stored value can't be shown, so turning it off starts empty.
          onChange({
            secret,
            value: row.isSet ? '' : row.value,
            replacing: false,
          })
        }
      />
      <IconButton
        label={t('env.remove', { name: label })}
        type="button"
        disabled={disabled}
        onClick={onRemove}
      >
        <X size={14} />
      </IconButton>
    </div>
  );
}

/** The Import .env panel: the files found, then a preview with checkboxes. */
export interface EnvImport {
  files: string[] | null;
  items: (ImportedVar & { checked: boolean })[] | null;
}

function joinPath(directory: string, file: string): string {
  return `${directory.replace(/[\\/]+$/, '')}\\${file}`;
}

/** Imported variables replace rows of the same name and are added otherwise. */
export function mergeImported(rows: EnvRow[], items: ImportedVar[]): EnvRow[] {
  const next = [...rows];
  for (const item of items) {
    const at = next.findIndex(
      (row) => row.name.trim().toUpperCase() === item.name.toUpperCase(),
    );
    const row: EnvRow = {
      key: at >= 0 ? next[at].key : crypto.randomUUID(),
      name: item.name,
      value: item.value,
      secret: item.secret,
      isSet: at >= 0 && next[at].isSet,
      replacing: item.secret,
    };
    if (at >= 0) next[at] = row;
    else if (next.length < 100) next.push(row);
  }
  return next;
}

export function EnvImportPanel({
  directory,
  state,
  onChange,
  onApply,
}: {
  directory: string;
  state: EnvImport;
  onChange: (state: EnvImport | null) => void;
  onApply: (items: ImportedVar[]) => void;
}) {
  const [error, setError] = useState<string | null>(null);
  // Looked up once, when the panel opens.
  useEffect(() => {
    if (!desktop || !directory) {
      onChange({ files: [], items: null });
      return;
    }
    let current = true;
    api
      .listEnvFiles(directory)
      .then((files) => current && onChange({ files, items: null }))
      .catch(() => current && onChange({ files: [], items: null }));
    return () => {
      current = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  async function load(path: string) {
    try {
      const items = await api.readEnvFile(path);
      setError(null);
      onChange({
        files: state.files,
        items: items.map((item) => ({ ...item, checked: true })),
      });
    } catch (e) {
      setError(errorMessage(e));
    }
  }
  async function choose() {
    try {
      const selected = await open({
        multiple: false,
        title: t('env.chooseFileTitle'),
        defaultPath: directory || undefined,
      });
      if (typeof selected === 'string') await load(selected);
    } catch (e) {
      setError(errorMessage(e));
    }
  }
  const patch = (
    name: string,
    change: Partial<ImportedVar & { checked: boolean }>,
  ) =>
    onChange({
      ...state,
      items: (state.items ?? []).map((item) =>
        item.name === name ? { ...item, ...change } : item,
      ),
    });
  const picked = (state.items ?? []).filter((item) => item.checked);
  return (
    <div className="env-import" role="group" aria-label={t('env.import')}>
      {state.items ? (
        <>
          {state.items.length ? (
            <ul className="env-import-list">
              {state.items.map((item) => (
                <li key={item.name}>
                  <label>
                    <input
                      type="checkbox"
                      checked={item.checked}
                      onChange={(event) =>
                        patch(item.name, { checked: event.target.checked })
                      }
                    />
                    <span className="mono" dir="ltr">
                      {item.name}
                    </span>
                  </label>
                  <Switch
                    label={t('env.secret', { name: item.name })}
                    checked={item.secret}
                    onChange={(secret) => patch(item.name, { secret })}
                  />
                </li>
              ))}
            </ul>
          ) : (
            <small>{t('env.noVariables')}</small>
          )}
          <small>{t('env.secretsNote')}</small>
          <div className="env-import-actions">
            <button
              type="button"
              className="button button-primary"
              disabled={!picked.length}
              onClick={() => onApply(picked)}
            >
              {t('env.importCount', { count: picked.length })}
            </button>
            <button
              type="button"
              className="button button-secondary"
              onClick={() => onChange(null)}
            >
              {t('common.cancel')}
            </button>
          </div>
        </>
      ) : (
        <>
          {state.files === null ? (
            <small>{t('env.looking')}</small>
          ) : state.files.length ? (
            <div className="chip-row">
              {state.files.map((file) => (
                <button
                  type="button"
                  key={file}
                  className="chip mono"
                  dir="ltr"
                  onClick={() => void load(joinPath(directory, file))}
                >
                  {file}
                </button>
              ))}
            </div>
          ) : (
            <small>{t('env.noFiles')}</small>
          )}
          <div className="env-import-actions">
            <button
              type="button"
              className="button button-secondary"
              disabled={!desktop}
              onClick={() => void choose()}
            >
              <FolderOpen size={14} />
              {t('env.chooseFile')}
            </button>
            <button
              type="button"
              className="button button-secondary"
              onClick={() => onChange(null)}
            >
              {t('common.cancel')}
            </button>
          </div>
        </>
      )}
      {error ? (
        <div className="inline-error" role="alert">
          {error}
        </div>
      ) : null}
    </div>
  );
}
