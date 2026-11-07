import { useRef, type KeyboardEvent, type PointerEvent } from 'react';
import { SPLIT_EQUAL, SPLIT_MAX, SPLIT_MIN, type Layout } from '../types';
import { workspace } from '../workspace';
import { t } from '../i18n';

const STEP = 20;
/** The stage's padding and the gap between panels, in pixels. */
const EDGE = 4;
const GAP = 4;

interface Props {
  layout: Layout;
  colSplit: number;
  rowSplit: number;
}

/** The draggable, focusable dividers between the panels of a 2- or 4-panel layout. */
export default function SplitDividers({ layout, colSplit, rowSplit }: Props) {
  const ref = useRef<HTMLDivElement>(null);
  if (layout === 1) return null;

  const drag = (axis: 'col' | 'row', event: PointerEvent<HTMLDivElement>) => {
    const stage = ref.current?.parentElement;
    if (!stage || event.button !== 0) return;
    event.preventDefault();
    const target = event.currentTarget;
    target.setPointerCapture(event.pointerId);
    const box = stage.getBoundingClientRect();
    // In right-to-left the first column is on the right.
    const rtl = getComputedStyle(stage).direction === 'rtl';
    const move = (e: globalThis.PointerEvent) => {
      const length = axis === 'col' ? box.width : box.height;
      const from =
        axis === 'row'
          ? e.clientY - box.top
          : rtl
            ? box.right - e.clientX
            : e.clientX - box.left;
      const room = length - 2 * EDGE - GAP;
      workspace.setSplit(
        axis,
        (1000 * (from - EDGE - GAP / 2)) / Math.max(1, room),
      );
    };
    const end = () => {
      target.removeEventListener('pointermove', move);
      target.removeEventListener('pointerup', end);
      target.removeEventListener('pointercancel', end);
    };
    target.addEventListener('pointermove', move);
    target.addEventListener('pointerup', end);
    target.addEventListener('pointercancel', end);
  };

  const key = (
    axis: 'col' | 'row',
    value: number,
    event: KeyboardEvent<HTMLDivElement>,
  ) => {
    const rtl = getComputedStyle(event.currentTarget).direction === 'rtl';
    const [less, more] =
      axis === 'row'
        ? ['ArrowUp', 'ArrowDown']
        : rtl
          ? ['ArrowRight', 'ArrowLeft']
          : ['ArrowLeft', 'ArrowRight'];
    const step = event.shiftKey ? STEP * 3 : STEP;
    if (event.key === less) workspace.setSplit(axis, value - step);
    else if (event.key === more) workspace.setSplit(axis, value + step);
    else if (event.key === 'Home') workspace.setSplit(axis, SPLIT_MIN);
    else if (event.key === 'End') workspace.setSplit(axis, SPLIT_MAX);
    else if (event.key === 'Enter') workspace.setSplit(axis, SPLIT_EQUAL);
    else return;
    event.preventDefault();
  };

  const divider = (axis: 'col' | 'row', value: number) => {
    const vertical = axis === 'col';
    const offset = `calc(${EDGE}px + (100% - ${2 * EDGE + GAP}px) * ${value / 1000})`;
    return (
      <div
        key={axis}
        className={`split-divider ${vertical ? 'split-vertical' : 'split-horizontal'}`}
        style={vertical ? { insetInlineStart: offset } : { top: offset }}
        role="separator"
        tabIndex={0}
        aria-orientation={vertical ? 'vertical' : 'horizontal'}
        aria-label={t(vertical ? 'split.columns' : 'split.rows')}
        aria-valuemin={SPLIT_MIN / 10}
        aria-valuemax={SPLIT_MAX / 10}
        aria-valuenow={Math.round(value / 10)}
        aria-valuetext={`${Math.round(value / 10)}% / ${100 - Math.round(value / 10)}%`}
        onPointerDown={(e) => drag(axis, e)}
        onDoubleClick={() => workspace.setSplit(axis, SPLIT_EQUAL)}
        onKeyDown={(e) => key(axis, value, e)}
      />
    );
  };

  return (
    <div ref={ref} className="split-layer">
      {divider('col', colSplit)}
      {layout === 4 && divider('row', rowSplit)}
    </div>
  );
}
