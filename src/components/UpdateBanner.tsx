import { useState } from 'react';
import { Download } from 'lucide-react';
import { workspace, useWorkspace } from '../workspace';
import { t } from '../i18n';
import { Modal } from './ui';

/** A calm notice under the title bar when a newer version is waiting. */
export default function UpdateBanner() {
  const { update, dismissedUpdate } = useWorkspace();
  const [notes, setNotes] = useState(false);
  if (!update || dismissedUpdate === update.version) return null;
  return (
    <div className="update-banner" role="status">
      <Download size={15} aria-hidden="true" />
      <strong>{t('updates.banner', { version: update.version })}</strong>
      <div className="update-banner-actions">
        <button
          className="button button-primary"
          onClick={() => workspace.requestUpdate()}
        >
          {t('updates.updateNow')}
        </button>
        <button
          className="button button-secondary"
          onClick={() => setNotes(true)}
        >
          {t('updates.whatsNew')}
        </button>
        <button
          className="button button-secondary"
          onClick={() => workspace.dismissUpdateBanner()}
        >
          {t('updates.later')}
        </button>
      </div>
      {notes ? (
        <Modal
          title={t('updates.notesTitle', { version: update.version })}
          onClose={() => setNotes(false)}
        >
          <pre className="update-notes" dir="auto">
            {update.notes || t('updates.noNotes')}
          </pre>
        </Modal>
      ) : null}
    </div>
  );
}
