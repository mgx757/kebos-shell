import { useCallback, useEffect, useState } from 'react';
import { open, save } from '@tauri-apps/plugin-dialog';
import {
  ArrowUp,
  Download,
  File,
  Folder,
  FolderSymlink,
  LoaderCircle,
  RefreshCw,
  Upload,
} from 'lucide-react';
import { api, errorMessage, onFilesDropped } from '../api';
import { t } from '../i18n';
import { baseName, humanSize, joinRemote, parentRemote } from '../sftpPaths';
import type { Host, SftpEntry, SftpListing } from '../types';
import { workspace } from '../workspace';
import { IconButton, Modal } from './ui';

/**
 * A host's files over SFTP: open folders, download a file, upload files by
 * the button or by dropping them on the window. Needs a key; the back end
 * never waits for a password.
 */
export default function HostFiles({
  host,
  onClose,
}: {
  host: Host;
  onClose: () => void;
}) {
  const [listing, setListing] = useState<SftpListing | null>(null);
  const [busy, setBusy] = useState<string | null>(t('hosts.files.loading'));
  const [error, setError] = useState<string | null>(null);
  /** An upload that waits: some of its names are in the folder already. */
  const [replace, setReplace] = useState<{
    paths: string[];
    names: string[];
  } | null>(null);

  const load = useCallback(
    async (path: string, keepError = false) => {
      setBusy(t('hosts.files.loading'));
      if (!keepError) setError(null);
      try {
        setListing(await api.sftpList(host.id, path));
      } catch (e) {
        setError(errorMessage(e));
      } finally {
        setBusy(null);
      }
    },
    [host.id],
  );
  useEffect(() => {
    void load('');
  }, [load]);

  const folder = listing?.path ?? '';

  const send = useCallback(
    async (paths: string[]) => {
      setReplace(null);
      if (!paths.length) return;
      setError(null);
      let failed = false;
      for (const path of paths) {
        const name = baseName(path);
        setBusy(t('hosts.files.uploading', { name }));
        try {
          await api.sftpUpload(host.id, path, folder);
        } catch (e) {
          failed = true;
          setError(
            t('hosts.files.uploadFailed', { name, reason: errorMessage(e) }),
          );
          break;
        }
      }
      setBusy(null);
      if (!failed) workspace.notify(t('hosts.files.uploaded'));
      // Files sent before a failure are there, so the folder is read again.
      void load(folder, failed);
    },
    [host.id, folder, load],
  );

  const upload = useCallback(
    async (paths: string[]) => {
      if (!paths.length || !folder || busy !== null || replace) return;
      setError(null);
      setBusy(t('hosts.files.checking'));
      try {
        const names = await api.sftpExisting(
          host.id,
          folder,
          paths.map(baseName),
        );
        if (names.length) {
          setReplace({ paths, names });
          setBusy(null);
          return;
        }
      } catch (e) {
        setError(errorMessage(e));
        setBusy(null);
        return;
      }
      await send(paths);
    },
    [host.id, folder, busy, replace, send],
  );

  // Files dropped anywhere on the window while this is open go here.
  useEffect(() => onFilesDropped((paths) => void upload(paths)), [upload]);

  async function chooseUpload() {
    const picked = await open({
      multiple: true,
      title: t('hosts.files.upload'),
    });
    if (!picked) return;
    void upload(Array.isArray(picked) ? picked : [picked]);
  }

  async function download(entry: SftpEntry) {
    const target = await save({
      defaultPath: entry.name,
      title: t('hosts.files.download'),
    });
    if (!target) return;
    setBusy(t('hosts.files.downloading', { name: entry.name }));
    setError(null);
    try {
      await api.sftpDownload(host.id, joinRemote(folder, entry.name), target);
      workspace.notify(t('hosts.files.downloaded', { name: entry.name }));
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  const locked = busy !== null || replace !== null;

  return (
    <Modal
      title={t('hosts.files.title', { name: host.name })}
      subtitle={t('hosts.files.note')}
      onClose={onClose}
    >
      <div className="host-files">
        <div className="host-files-bar">
          <IconButton
            label={t('hosts.files.up')}
            disabled={!folder || folder === '/' || locked}
            onClick={() => void load(parentRemote(folder))}
          >
            <ArrowUp size={15} />
          </IconButton>
          <bdi className="host-files-path" dir="ltr" title={folder}>
            {folder || '…'}
          </bdi>
          <IconButton
            label={t('hosts.files.refresh')}
            disabled={locked}
            onClick={() => void load(folder)}
          >
            <RefreshCw size={14} />
          </IconButton>
          <button
            type="button"
            className="button button-secondary"
            disabled={!folder || locked}
            onClick={() => void chooseUpload()}
          >
            <Upload size={14} />
            {t('hosts.files.upload')}
          </button>
        </div>
        {busy ? (
          <p className="host-files-busy" role="status">
            <LoaderCircle size={14} className="spin" /> {busy}
          </p>
        ) : null}
        {error ? (
          <div className="inline-error" role="alert">
            {error}
          </div>
        ) : null}
        {replace ? (
          <div className="host-files-replace" role="alert">
            <p>
              {t('hosts.files.exists', {
                names: replace.names.join(t('hosts.files.nameSeparator')),
              })}
            </p>
            <div className="host-files-replace-actions">
              <button
                type="button"
                className="button button-secondary"
                onClick={() => setReplace(null)}
              >
                {t('common.cancel')}
              </button>
              {replace.paths.length > replace.names.length ? (
                <button
                  type="button"
                  className="button button-secondary"
                  onClick={() =>
                    void send(
                      replace.paths.filter(
                        (path) => !replace.names.includes(baseName(path)),
                      ),
                    )
                  }
                >
                  {t('hosts.files.skipExisting')}
                </button>
              ) : null}
              <button
                type="button"
                className="button button-primary"
                onClick={() => void send(replace.paths)}
              >
                {t('hosts.files.replace')}
              </button>
            </div>
          </div>
        ) : null}
        {listing ? (
          <ul className="host-files-list" aria-label={folder}>
            {listing.entries.length === 0 ? (
              <li className="host-files-empty">{t('hosts.files.empty')}</li>
            ) : null}
            {listing.entries.map((entry) => (
              <li key={entry.name}>
                <button
                  type="button"
                  className="host-file"
                  disabled={locked}
                  onDoubleClick={() =>
                    entry.folder || entry.link
                      ? void load(joinRemote(folder, entry.name))
                      : void download(entry)
                  }
                  title={entry.permissions}
                >
                  {entry.folder ? (
                    <Folder size={15} className="host-file-folder" />
                  ) : entry.link ? (
                    <FolderSymlink size={15} />
                  ) : (
                    <File size={15} />
                  )}
                  <bdi className="host-file-name" dir="auto">
                    {entry.name}
                  </bdi>
                  <span className="host-file-size" dir="ltr">
                    {entry.folder ? '' : humanSize(entry.size)}
                  </span>
                  <span className="host-file-date" dir="ltr">
                    {entry.modified}
                  </span>
                </button>
                {!entry.folder && !entry.link ? (
                  <IconButton
                    label={t('hosts.files.downloadNamed', { name: entry.name })}
                    disabled={locked}
                    onClick={() => void download(entry)}
                  >
                    <Download size={14} />
                  </IconButton>
                ) : null}
              </li>
            ))}
            {listing.more > 0 ? (
              <li className="host-files-empty">
                {t('hosts.files.more', { count: listing.more })}
              </li>
            ) : null}
          </ul>
        ) : null}
        <p className="host-files-drop">{t('hosts.files.drop')}</p>
      </div>
    </Modal>
  );
}
