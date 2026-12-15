import { useEffect, useState } from 'react';
import { agentOf } from './askAgent';
import { blockViewOf } from './blockView';
import type { Session } from './types';
import { useWorkspace } from './workspace';

export interface AgentTab {
  session: Session;
  agent: string;
}

/** How often the agent list is read again: an agent starts and ends inside a
 * tab without the tab itself changing. */
export const AGENT_TABS_EVERY_MS = 1500;

/** The tabs running an AI agent now, known by the command their running
 * block started with. */
export function useAgentTabs(): AgentTab[] {
  const { sessions } = useWorkspace();
  const [tick, setTick] = useState(0);
  useEffect(() => {
    const timer = window.setInterval(
      () => setTick((n) => n + 1),
      AGENT_TABS_EVERY_MS,
    );
    return () => window.clearInterval(timer);
  }, []);
  void tick;
  return sessions.flatMap((session) => {
    if (session.status !== 'running' || session.projectId) return [];
    const agent = agentOf(blockViewOf(session.id)?.runningCommand() ?? '');
    return agent ? [{ session, agent }] : [];
  });
}
