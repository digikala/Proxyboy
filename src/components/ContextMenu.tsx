import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Check } from 'lucide-react';
import { Kbd, cx } from './ui';

export type MenuItem =
  | {
      label: string;
      onSelect: () => void;
      disabled?: boolean;
      danger?: boolean;
      /** Set on the choices of a group where one is in effect; the chosen one gets a tick. */
      checked?: boolean;
      /** With `checked`: the item is switched on and off by itself instead of being one of a group. */
      toggle?: boolean;
      /** The key that does the same, shown at the right. */
      hint?: string;
    }
  | 'separator';

export interface MenuState {
  x: number;
  y: number;
  items: MenuItem[];
}

export function ContextMenu({ menu, onClose }: { menu: MenuState; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ x: menu.x, y: menu.y });

  // Keep the menu inside the window when opened near the right or bottom edge.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const { width, height } = el.getBoundingClientRect();
    setPos({
      x: Math.max(4, Math.min(menu.x, window.innerWidth - width - 4)),
      y: Math.max(4, Math.min(menu.y, window.innerHeight - height - 4)),
    });
  }, [menu]);

  useEffect(() => {
    const close = () => onClose();
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    window.addEventListener('mousedown', close);
    window.addEventListener('blur', close);
    window.addEventListener('resize', close);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('mousedown', close);
      window.removeEventListener('blur', close);
      window.removeEventListener('resize', close);
      window.removeEventListener('keydown', onKey);
    };
  }, [onClose]);

  // A menu with choices keeps a column for the tick, so its labels line up.
  const hasChoices = menu.items.some((item) => item !== 'separator' && item.checked !== undefined);

  return (
    <div
      ref={ref}
      role="menu"
      className="fixed z-50 min-w-[190px] rounded-lg border border-strong bg-menu p-1 text-[12px] shadow-drop"
      style={{ left: pos.x, top: pos.y }}
      onMouseDown={(e) => e.stopPropagation()}
      onContextMenu={(e) => e.preventDefault()}
    >
      {menu.items.map((item, index) =>
        item === 'separator' ? (
          <div key={index} className="mx-1.5 my-1 h-px bg-line" />
        ) : (
          <button
            key={index}
            type="button"
            role={item.checked === undefined ? 'menuitem' : item.toggle ? 'menuitemcheckbox' : 'menuitemradio'}
            aria-checked={item.checked}
            disabled={item.disabled}
            onClick={() => {
              onClose();
              item.onSelect();
            }}
            className={cx('flex h-[26px] w-full items-center gap-1.5 rounded-[5px] px-2.5 text-left whitespace-nowrap hover:bg-select disabled:opacity-40 disabled:hover:bg-transparent', item.danger && 'text-err')}
          >
            {hasChoices && <span className="flex w-3.5 shrink-0 justify-center">{item.checked && <Check size={13} />}</span>}
            <span className="flex-1">{item.label}</span>
            {item.hint && (
              <Kbd bare className="pl-4">
                {item.hint}
              </Kbd>
            )}
          </button>
        ),
      )}
    </div>
  );
}
