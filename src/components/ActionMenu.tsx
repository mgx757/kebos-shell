import { useEffect, useRef } from 'react';

/** A small pop-up list of actions at a screen position, like the tab menu:
 * arrows move, Enter chooses, Esc and any outside click close it. */
export default function ActionMenu({
  at,
  items,
  onClose,
}: {
  at: { x: number; y: number };
  items: { label: string; run: () => void }[];
  onClose: () => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    box.current?.querySelector<HTMLButtonElement>('button')?.focus();
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onClose();
      if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
      event.preventDefault();
      const buttons = [
        ...(box.current?.querySelectorAll<HTMLButtonElement>(
          '[role="menuitem"]',
        ) ?? []),
      ];
      const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
      const step = event.key === 'ArrowDown' ? 1 : -1;
      buttons[(at + step + buttons.length) % buttons.length]?.focus();
    };
    window.addEventListener('pointerdown', onClose);
    window.addEventListener('blur', onClose);
    window.addEventListener('keydown', key);
    return () => {
      window.removeEventListener('pointerdown', onClose);
      window.removeEventListener('blur', onClose);
      window.removeEventListener('keydown', key);
    };
  }, [onClose]);
  return (
    <div
      ref={box}
      className="context-menu"
      role="menu"
      style={{ left: at.x, top: at.y }}
      onPointerDown={(event) => event.stopPropagation()}
    >
      {items.map((item) => (
        <button
          key={item.label}
          type="button"
          role="menuitem"
          onClick={() => {
            onClose();
            item.run();
          }}
        >
          {item.label}
        </button>
      ))}
    </div>
  );
}
