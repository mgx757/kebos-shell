import { useEffect, useState } from 'react';
import { Copy, Download, Link2, RefreshCw, Trash2, Unplug } from 'lucide-react';
import { api, desktop, errorMessage } from '../api';
import type { McpCall, Settings } from '../types';
import { useWorkspace, workspace } from '../workspace';
import { Badge, IconButton, Switch } from './ui';
import { t } from '../i18n';
import { claudeSetup, codexSetup } from '../mcpApproval';
import { callsCsv, filterCalls, type CallFilter } from '../mcpCalls';

function time(at: number): string {
  return new Date(at).toLocaleTimeString();
}

/** "AI agents (MCP)": the switches, setup commands, recent calls and Disconnect. */
export default function McpSettings() {
  const { settings } = useWorkspace();
  const [error, setError] = useState<string | null>(null);
  const [exe, setExe] = useState('');
  const [calls, setCalls] = useState<McpCall[]>([]);
  const [filter, setFilter] = useState<CallFilter>('all');
  const [connecting, setConnecting] = useState<string | null>(null);
  async function connect(agent: 'claude' | 'codex') {
    setError(null);
    setConnecting(agent);
    try {
      const where = await api.mcpConnectAgent(agent);
      workspace.notify(
        agent === 'claude'
          ? t('settings.mcp.connectedClaude')
          : t('settings.mcp.connectedCodex', { path: where }),
      );
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setConnecting(null);
    }
  }
  function save(patch: Partial<Settings>) {
    setError(null);
    workspace.saveSettings(patch).catch((e) => setError(errorMessage(e)));
  }
  function refresh() {
    api
      .mcpRecentCalls()
      .then(setCalls)
      .catch(() => undefined);
  }
  useEffect(() => {
    if (!desktop) return;
    api
      .mcpBridgePath()
      .then(setExe)
      .catch(() => undefined);
    refresh();
  }, []);
  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      workspace.notify(t('settings.mcp.copied'));
    } catch {
      workspace.notify(t('terminal.clipboardFailed'), true);
    }
  }
  async function disconnect() {
    try {
      await api.disconnectMcpAgents();
      workspace.notify(t('settings.mcp.disconnected'));
      refresh();
    } catch (e) {
      setError(errorMessage(e));
    }
  }
  const claude = exe ? claudeSetup(exe, 'powershell') : '';
  const claudeCmd = exe ? claudeSetup(exe, 'cmd') : '';
  const codex = exe ? codexSetup(exe) : '';
  return (
    <section className="settings-block">
      <h2 className="block-title">{t('settings.mcp.title')}</h2>
      <div className="settings-list">
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.mcp.enabled')}</h3>
            <p>{t('settings.mcp.enabledNote')}</p>
          </div>
          <Switch
            label={t('settings.mcp.enabled')}
            checked={settings.mcpEnabled}
            onChange={(mcpEnabled) => save({ mcpEnabled })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.mcp.actions')}</h3>
            <p>{t('settings.mcp.actionsNote')}</p>
          </div>
          <Switch
            label={t('settings.mcp.actions')}
            checked={settings.mcpActions}
            disabled={!settings.mcpEnabled}
            onChange={(mcpActions) => save({ mcpActions })}
          />
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.mcp.readSsh')}</h3>
            <p>{t('settings.mcp.readSshNote')}</p>
          </div>
          <Switch
            label={t('settings.mcp.readSsh')}
            checked={settings.mcpReadSsh}
            disabled={!settings.mcpEnabled}
            onChange={(mcpReadSsh) => save({ mcpReadSsh })}
          />
        </div>
        <div className="settings-row settings-control settings-stacked">
          <div>
            <h3>{t('settings.mcp.setup')}</h3>
            <p>{t('settings.mcp.setupNote')}</p>
          </div>
          <div className="mcp-setup">
            <div className="mcp-connect">
              <button
                type="button"
                className="button button-primary"
                disabled={!exe || connecting !== null}
                onClick={() => void connect('claude')}
              >
                <Link2 size={14} />
                {t('settings.mcp.connectClaude')}
              </button>
              <button
                type="button"
                className="button button-primary"
                disabled={!exe || connecting !== null}
                onClick={() => void connect('codex')}
              >
                <Link2 size={14} />
                {t('settings.mcp.connectCodex')}
              </button>
              <p>{t('settings.mcp.connectNote')}</p>
            </div>
            <pre className="agent-change" dir="ltr">
              {claude}
            </pre>
            <button
              type="button"
              className="button button-secondary"
              disabled={!claude}
              onClick={() => void copy(claude)}
            >
              <Copy size={14} />
              {t('settings.mcp.copyClaude')}
            </button>
            <pre className="agent-change" dir="ltr">
              {claudeCmd}
            </pre>
            <button
              type="button"
              className="button button-secondary"
              disabled={!claudeCmd}
              onClick={() => void copy(claudeCmd)}
            >
              <Copy size={14} />
              {t('settings.mcp.copyClaudeCmd')}
            </button>
            <pre className="agent-change" dir="ltr">
              {codex}
            </pre>
            <button
              type="button"
              className="button button-secondary"
              disabled={!codex}
              onClick={() => void copy(codex)}
            >
              <Copy size={14} />
              {t('settings.mcp.copyCodex')}
            </button>
          </div>
        </div>
        <div className="settings-row settings-control settings-stacked">
          <div>
            <h3>{t('settings.mcp.rules')}</h3>
            <p>{t('settings.mcp.rulesNote')}</p>
          </div>
          {settings.mcpRules.length === 0 ? (
            <p className="mcp-rules-none">{t('settings.mcp.rulesNone')}</p>
          ) : (
            <ul className="mcp-rules" aria-label={t('settings.mcp.rules')}>
              {settings.mcpRules.map((rule) => (
                <li key={`${rule.folder}\n${rule.command}`}>
                  <div>
                    <code dir="ltr">{rule.command}</code>
                    <small dir="ltr">{rule.folder}</small>
                  </div>
                  <IconButton
                    label={t('settings.mcp.removeRule')}
                    onClick={() =>
                      save({
                        mcpRules: settings.mcpRules.filter((r) => r !== rule),
                      })
                    }
                  >
                    <Trash2 size={14} />
                  </IconButton>
                </li>
              ))}
            </ul>
          )}
        </div>
        <div className="settings-row settings-control settings-stacked">
          <div className="mcp-calls-head">
            <div>
              <h3>{t('settings.mcp.recent')}</h3>
              <p>{t('settings.mcp.recentNote')}</p>
            </div>
            <IconButton label={t('settings.mcp.refresh')} onClick={refresh}>
              <RefreshCw size={14} />
            </IconButton>
            <IconButton
              label={t('settings.mcp.exportCalls')}
              disabled={!calls.length}
              onClick={() => void copy(callsCsv(filterCalls(calls, filter)))}
            >
              <Download size={14} />
            </IconButton>
          </div>
          <div
            className="mcp-filter"
            role="radiogroup"
            aria-label={t('settings.mcp.filter')}
          >
            {(['all', 'actions', 'granted', 'refused'] as const).map((f) => (
              <button
                key={f}
                type="button"
                role="radio"
                aria-checked={filter === f}
                className={filter === f ? 'on' : ''}
                onClick={() => setFilter(f)}
              >
                {t(`settings.mcp.filters.${f}`)}
              </button>
            ))}
          </div>
          {filterCalls(calls, filter).length ? (
            <ul
              className="mcp-calls"
              aria-label={t('settings.mcp.recent')}
              dir="ltr"
            >
              {filterCalls(calls, filter).map((call, i) => (
                <li key={`${call.at}-${i}`}>
                  <span className="mcp-call-time">{time(call.at)}</span>
                  <code>{call.tool}</code>
                  <span className="mcp-call-session">
                    {call.session ?? '—'}
                  </span>
                  <Badge tone={call.allowed ? 'success' : 'danger'}>
                    {call.allowed
                      ? t('settings.mcp.allowed')
                      : t('settings.mcp.refused')}
                  </Badge>
                  {call.granted ? (
                    <Badge tone="warning">{t('settings.mcp.granted')}</Badge>
                  ) : null}
                </li>
              ))}
            </ul>
          ) : (
            <p className="mcp-calls-empty">{t('settings.mcp.noCalls')}</p>
          )}
        </div>
        <div className="settings-row settings-control">
          <div>
            <h3>{t('settings.mcp.disconnect')}</h3>
            <p>{t('settings.mcp.disconnectNote')}</p>
          </div>
          <button
            type="button"
            className="button button-secondary"
            disabled={!settings.mcpEnabled}
            onClick={() => void disconnect()}
          >
            <Unplug size={14} />
            {t('settings.mcp.disconnect')}
          </button>
        </div>
      </div>
      {error ? (
        <div className="inline-error settings-error" role="alert">
          {error}
        </div>
      ) : null}
    </section>
  );
}
