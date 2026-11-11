import { save } from '@tauri-apps/plugin-dialog';
import { api, errorMessage } from './api';
import { t } from './i18n';
import {
  bufferAnsi,
  bufferText,
  exportName,
  terminalOf,
} from './terminalRegistry';
import { workspace } from './workspace';

/** "Save output…": asks where, then writes the session's whole buffer,
 * or only `rows` (one command block). A `.log`
 * keeps the ANSI codes; anything else is plain text. */
export async function exportOutput(
  sessionId: string,
  name: string,
  rows?: readonly [number, number],
) {
  const term = terminalOf(sessionId);
  if (!term || term.buffer.active.length === 0) {
    workspace.notify(t('exportOutput.empty'), true);
    return;
  }
  try {
    const path = await save({
      title: t('exportOutput.title'),
      defaultPath: exportName(name, 'txt'),
      filters: [
        { name: t('exportOutput.text'), extensions: ['txt'] },
        { name: t('exportOutput.log'), extensions: ['log'] },
      ],
    });
    if (!path) return;
    const keepCodes = path.toLowerCase().endsWith('.log');
    await api.saveOutput(
      path,
      keepCodes ? bufferAnsi(term, rows) : bufferText(term, rows),
    );
    workspace.notify(t('exportOutput.saved'));
  } catch (error) {
    workspace.notify(errorMessage(error), true);
  }
}
