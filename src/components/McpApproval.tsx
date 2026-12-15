import { useEffect, useRef, useState } from 'react';
import { api, errorMessage, onMcpApproval } from '../api';
import type { McpPrompt } from '../types';
import { workspace } from '../workspace';
import { Modal } from './ui';
import { t } from '../i18n';
import {
  ALLOW_DELAY_MS,
  secondsLeft,
  shownDetail,
  swallowKey,
} from '../mcpApproval';

/** An AI agent asks to take an action. Deny is the default and has focus;
 * Enter never approves; no answer in 60 seconds denies (the back end decides
 * that, this only counts down). */
export default function McpApproval() {
  const [prompt, setPrompt] = useState<McpPrompt | null>(null);
  useEffect(() => {
    const stop = onMcpApproval(setPrompt);
    // A window that loads while a request is open still shows it.
    api
      .mcpPendingApproval()
      .then((pending) => setPrompt((now) => now ?? pending))
      .catch(() => undefined);
    return stop;
  }, []);
  if (!prompt) return null;
  return (
    <ApprovalDialog
      key={prompt.id}
      prompt={prompt}
      done={() => setPrompt(null)}
    />
  );
}

function ApprovalDialog({
  prompt,
  done,
}: {
  prompt: McpPrompt;
  done: () => void;
}) {
  const [now, setNow] = useState(Date.now());
  const [armed, setArmed] = useState(false);
  const deny = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    // After the dialog's own focus pass, which picks its first button.
    const focus = window.setTimeout(() => deny.current?.focus(), 0);
    const arm = window.setTimeout(() => setArmed(true), ALLOW_DELAY_MS);
    const tick = window.setInterval(() => setNow(Date.now()), 1000);
    return () => {
      window.clearTimeout(focus);
      window.clearTimeout(arm);
      window.clearInterval(tick);
    };
  }, []);
  function answer(allow: boolean, remember?: 'tenMinutes' | 'always') {
    done();
    api.answerMcpApproval(prompt.id, allow, remember).then(
      (taken) => {
        if (!taken) workspace.notify(t('mcp.approval.expired'), true);
      },
      (error) => workspace.notify(errorMessage(error), true),
    );
  }
  return (
    <Modal
      title={t('mcp.approval.title')}
      subtitle={t('mcp.approval.subtitle')}
      onClose={() => answer(false)}
    >
      <div
        className="confirm-body mcp-approval"
        onKeyDownCapture={(event) => {
          const onAllow =
            (event.target as HTMLElement).dataset.allow === 'true';
          if (swallowKey(event.key, onAllow)) {
            event.preventDefault();
            event.stopPropagation();
          }
        }}
      >
        <dl className="mcp-facts">
          <dt>{t('mcp.approval.agentTab')}</dt>
          <dd>{prompt.tab ?? t('mcp.approval.outsideApp')}</dd>
          <dt>{t('mcp.approval.action')}</dt>
          <dd>{t(`mcp.tools.${prompt.tool}`)}</dd>
          <dt>{t('mcp.approval.target')}</dt>
          <dd dir="auto">{prompt.target}</dd>
          {prompt.folder ? (
            <>
              <dt>{t('mcp.approval.folder')}</dt>
              <dd dir="ltr">{prompt.folder}</dd>
            </>
          ) : null}
        </dl>
        <pre
          className="mcp-detail"
          dir="ltr"
          aria-label={t('mcp.approval.detail')}
        >
          {shownDetail(prompt.detail)}
        </pre>
        <p className="mcp-warning">{t('mcp.approval.warning')}</p>
        <p className="mcp-countdown" aria-live="off">
          {t('mcp.approval.countdown', {
            seconds: secondsLeft(prompt.deadline, now),
          })}
        </p>
        <div className="form-footer">
          <button
            ref={deny}
            type="button"
            className="button button-secondary"
            onClick={() => answer(false)}
          >
            {t('mcp.approval.deny')}
          </button>
          <button
            type="button"
            data-allow="true"
            className="button button-secondary"
            aria-disabled={!armed}
            title={t('mcp.approval.allowTenMinutesNote')}
            onClick={() => {
              if (armed) answer(true, 'tenMinutes');
            }}
          >
            {t('mcp.approval.allowTenMinutes')}
          </button>
          {prompt.folder ? (
            <button
              type="button"
              data-allow="true"
              className="button button-secondary"
              aria-disabled={!armed}
              title={t('mcp.approval.allowAlwaysNote')}
              onClick={() => {
                if (armed) answer(true, 'always');
              }}
            >
              {t('mcp.approval.allowAlways')}
            </button>
          ) : null}
          <button
            type="button"
            data-allow="true"
            className="button button-danger"
            aria-disabled={!armed}
            onClick={() => {
              if (armed) answer(true);
            }}
          >
            {t('mcp.approval.allowOnce')}
          </button>
        </div>
      </div>
    </Modal>
  );
}
