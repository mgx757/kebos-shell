import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from 'react';
import type { WheelEvent } from 'react';
import type { Layout, Session } from '../types';
import { GROUP_TINTS, groupsOf } from '../groups';
import { tabKey, useWorkspace, workspace } from '../workspace';
import { t } from '../i18n';
import SessionTab from './SessionTab';
import { tabDot, topDot } from '../tabMark';
import type { TabDot } from '../tabMark';

/** The chip that starts a tab group: its number, in the group's tint. */
function GroupChip({
  group,
  shown,
  pinned = false,
  count,
  dot = null,
  asked = null,
}: {
  group: number;
  shown: boolean;
  pinned?: boolean;
  /** Sessions in a collapsed group, for its tooltip. */
  count?: number;
  /** The one dot of the group's tabs, by priority. */
  dot?: TabDot | null;
  /** The text of a member's request, for the tooltip. */
  asked?: string | null;
}) {
  const label =
    dot === 'attention'
      ? t('tabDot.asked', { text: asked ?? '' })
      : dot === 'working'
        ? t('tabDot.working')
        : dot === 'finished'
          ? t('tabDot.finished')
          : '';
  return (
    <button
      type="button"
      className={`group-chip ${pinned ? 'pinned' : ''}`}
      data-tint={group % GROUP_TINTS}
      data-group-chip={pinned ? undefined : group}
      aria-label={t('tab.showGroup', { n: group + 1 })}
      aria-pressed={shown}
      title={
        (count === undefined
          ? t('tab.group', { n: group + 1 })
          : t('tab.groupSessions', { n: group + 1, count })) +
        (label ? ` · ${label}` : '')
      }
      tabIndex={pinned ? -1 : 0}
      onClick={() => workspace.showGroup(group)}
    >
      {group + 1}
      {dot ? (
        <i className="chip-dot" data-dot={dot} aria-hidden="true" />
      ) : null}
    </button>
  );
}

/**
 * The tabs of the title bar. In 2 and 4 panels they form groups the size of
 * the layout, each starting with a numbered chip. When they don't fit, the
 * bar scrolls sideways with the wheel and fades at the hidden edges.
 */
export default function TabBar({
  sessions,
  activeId,
  onTerminal,
  panes,
  layout,
  group,
}: {
  sessions: Session[];
  activeId: string | null;
  onTerminal: boolean;
  panes: (string | null)[];
  layout: Layout;
  group: number;
}) {
  const scroller = useRef<HTMLDivElement>(null);
  const [fade, setFade] = useState({ left: false, right: false });
  const [chipHidden, setChipHidden] = useState(false);
  const grouped = layout > 1;
  const { commandStates, finishedUnseen, settings, attention } = useWorkspace();
  // A group's chip shows the one highest-priority dot of its running tabs:
  // red > orange > green with a ring > green.
  const groupDot = (members: Session[]): TabDot =>
    topDot(
      members
        .filter((s) => s.status === 'running')
        .map((s) =>
          tabDot(
            attention[s.id] !== undefined,
            settings.commandStatus ? commandStates[s.id]?.state : undefined,
            finishedUnseen[s.id] === true,
          ),
        ),
    );
  const groupAsked = (members: Session[]): string | null =>
    groupDot(members) === 'attention'
      ? (members.map((s) => attention[s.id]).find((x) => x !== undefined) ??
        null)
      : null;
  const inView = (id: string) =>
    onTerminal && panes.slice(0, layout).includes(id);

  const measure = useCallback(() => {
    const el = scroller.current;
    if (!el) return;
    const room = el.scrollWidth - el.clientWidth;
    // In RTL, Chromium's scrollLeft runs from 0 down to -room.
    const rtl = getComputedStyle(el).direction === 'rtl';
    const fromLeft = rtl ? room + el.scrollLeft : el.scrollLeft;
    const left = room > 1 && fromLeft > 1;
    const right = room > 1 && fromLeft < room - 1;
    setFade((old) =>
      old.left === left && old.right === right ? old : { left, right },
    );
    const chip = el.querySelector<HTMLElement>(`[data-group-chip="${group}"]`);
    if (!chip) {
      setChipHidden(false);
      return;
    }
    const bar = el.getBoundingClientRect();
    const box = chip.getBoundingClientRect();
    setChipHidden(box.left < bar.left - 1 || box.right > bar.right + 1);
  }, [group]);

  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [measure]);
  useLayoutEffect(measure, [measure, sessions, layout]);

  // A newly shown group scrolls into view.
  useEffect(() => {
    scroller.current
      ?.querySelector(`[data-group-chip="${group}"]`)
      ?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }, [group, layout]);

  const wheel = (event: WheelEvent<HTMLDivElement>) => {
    const el = event.currentTarget;
    if (!event.deltaY || Math.abs(event.deltaX) > Math.abs(event.deltaY))
      return;
    const rtl = getComputedStyle(el).direction === 'rtl';
    el.scrollLeft += rtl ? -event.deltaY : event.deltaY;
  };

  const tab = (session: Session) => (
    <SessionTab
      key={tabKey(session.id)}
      session={session}
      selected={session.id === activeId && onTerminal}
      inView={inView(session.id)}
    />
  );

  return (
    <div className="tab-strip">
      {grouped && chipHidden ? <GroupChip group={group} shown pinned /> : null}
      <div
        ref={scroller}
        className={`top-tabs ${fade.left ? 'fade-left' : ''} ${fade.right ? 'fade-right' : ''}`}
        role="tablist"
        aria-label={t('app.sessionTabs')}
        onScroll={measure}
        onWheel={wheel}
      >
        {grouped
          ? groupsOf(sessions, layout).map((members, index) => (
              <div
                key={index}
                className={`tab-group ${index === group && onTerminal ? 'shown' : ''}`}
                data-tint={index % GROUP_TINTS}
                role="presentation"
              >
                {index === group ? (
                  <>
                    <GroupChip
                      group={index}
                      shown
                      dot={groupDot(members)}
                      asked={groupAsked(members)}
                    />
                    {members.map(tab)}
                  </>
                ) : (
                  <GroupChip
                    group={index}
                    shown={false}
                    count={members.length}
                    dot={groupDot(members)}
                    asked={groupAsked(members)}
                  />
                )}
              </div>
            ))
          : sessions.map(tab)}
      </div>
    </div>
  );
}
