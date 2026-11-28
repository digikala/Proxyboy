import { useEffect, useRef, type ButtonHTMLAttributes, type ComponentProps, type HTMLAttributes, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from 'react';
import { Check, X } from 'lucide-react';
import type { TraceLevel } from '../lib/types';
import { keys } from '../lib/platform';

export function cx(...parts: (string | false | null | undefined)[]): string {
  return parts.filter(Boolean).join(' ');
}

// ---------------------------------------------------------------- text

/** Section label and column header: small, mono, uppercase, faint. */
export function Caption({ className, ...props }: HTMLAttributes<HTMLDivElement>) {
  return <div {...props} className={cx('font-mono text-[10px] tracking-[0.08em] text-faint uppercase', className)} />;
}

/** A key hint, as in "⌘K". Written the Mac way; on Windows it is shown as "Ctrl+K". */
export function Kbd({ children, bare, className }: { children: ReactNode; bare?: boolean; className?: string }) {
  return <kbd className={cx('font-mono text-[10px] text-faint', !bare && 'rounded-[3px] border border-strong px-[5px] py-px', className)}>{typeof children === 'string' ? keys(children) : children}</kbd>;
}

/** The mark of a flow that a rule touched, and of the verb that is active. The only solid lime in the app. */
const TAG_SIZE = {
  10: 'px-1.5 text-[10px] leading-[14px] tracking-[0.03em]',
  12: 'px-1.5 text-[12px] leading-[16px]',
  14: 'px-[7px] text-[14px] leading-[19px]',
};

/** `size` is the type size: 10 on a flow, or that of the text around it in the command field (12) and the command bar (14). */
export function Tag({ children, size = 10, className }: { children: ReactNode; size?: 10 | 12 | 14; className?: string }) {
  return (
    <span className={cx('inline-block shrink-0 rounded-[3px] bg-signal py-px font-mono font-semibold whitespace-nowrap text-on-signal', TAG_SIZE[size], className)}>
      {children}
    </span>
  );
}

type Tone = 'signal' | 'warn' | 'err';

const CHIP_TONE: Record<Tone, string> = {
  signal: 'border-signal-line bg-signal-bg text-signal-fg',
  // A port that opened with a warning, or could not open.
  warn: 'border-warn/45 bg-transparent text-warn',
  err: 'border-err/45 bg-err-bg text-err',
};

/**
 * A rule or port that is on: `verb` in weight, `children` beside it. A button when it
 * has somewhere to go, otherwise a label (pass `small` for the state beside a title).
 */
export function LiveChip({
  verb,
  children,
  tone = 'signal',
  small,
  className,
  ...props
}: Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'children'> & { verb?: ReactNode; children?: ReactNode; tone?: Tone; small?: boolean }) {
  const look = cx(
    'inline-flex shrink-0 items-center gap-1.5 border font-mono text-[11px] whitespace-nowrap',
    small ? 'rounded-[3px] px-2 py-0.5' : 'h-[22px] rounded-[4px] px-2',
    CHIP_TONE[tone],
    className,
  );
  const content = (
    <>
      {verb !== undefined && <span className="font-semibold">{verb}</span>}
      {children !== undefined && <span className={verb !== undefined && tone === 'signal' ? 'text-muted' : undefined}>{children}</span>}
    </>
  );
  if (props.onClick === undefined) return <span className={look}>{content}</span>;
  return (
    <button type="button" {...props} className={look}>
      {content}
    </button>
  );
}

// ---------------------------------------------------------------- buttons

type ButtonProps = ComponentProps<'button'> & {
  /** `signal` is the outline of something done or live, not a call to action. */
  variant?: 'raised' | 'ghost' | 'signal' | 'danger';
  size?: 'md' | 'sm' | 'xs';
};

export function Button({ variant = 'raised', size = 'md', className, type = 'button', ...props }: ButtonProps) {
  return (
    <button
      {...props}
      type={type}
      className={cx(
        'inline-flex shrink-0 items-center justify-center gap-1.5 border text-[12px] whitespace-nowrap disabled:opacity-40',
        size === 'md' && 'h-7 rounded-[5px] px-2.5',
        size === 'sm' && 'h-6 rounded-[5px] px-[9px]',
        size === 'xs' && 'h-[22px] rounded-[4px] px-2 text-[11px]',
        variant === 'raised' && 'border-strong bg-raised text-fg hover:bg-raised-hover active:bg-raised-active',
        variant === 'ghost' && 'border-strong bg-transparent text-muted hover:bg-hover hover:text-fg',
        variant === 'signal' && 'border-signal-line bg-transparent font-medium text-signal-fg hover:bg-signal-bg',
        variant === 'danger' && 'border-strong bg-transparent text-err hover:bg-err-bg',
        className,
      )}
    />
  );
}

export function IconButton({ active, className, label, type = 'button', ...props }: ButtonHTMLAttributes<HTMLButtonElement> & { active?: boolean; label: string }) {
  return (
    <button
      {...props}
      type={type}
      title={label}
      aria-label={label}
      className={cx(
        'inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-[5px] text-muted hover:bg-hover hover:text-fg disabled:opacity-40',
        active && 'bg-select text-fg',
        className,
      )}
    />
  );
}

// ---------------------------------------------------------------- on and off

/** On is lime: Proxyboy is doing something. */
export function Switch({ checked, onChange, label, disabled, className }: { checked: boolean; onChange: (checked: boolean) => void; label: string; disabled?: boolean; className?: string }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      title={label}
      disabled={disabled}
      onClick={(e) => {
        e.stopPropagation();
        onChange(!checked);
      }}
      className={cx('flex h-4 w-7 shrink-0 items-center rounded-full p-0.5 disabled:opacity-50', checked ? 'justify-end bg-signal' : 'justify-start bg-switch-off', className)}
    >
      <span className="h-3 w-3 rounded-full bg-on-signal" />
    </button>
  );
}

/**
 * A checkbox with an optional text label; clicking either toggles it.
 *
 * It is one <button>, deliberately not a <label> wrapping a button with a tick that
 * mounts and unmounts. With that structure WebKit (the app's webview) could not untick
 * a box: the click landed on the tick icon, React removed the icon while handling it,
 * and WebKit's label handling, no longer finding the click target inside the control,
 * clicked the control a second time, ticking it again. Here there is no label to do
 * that, and the tick stays in the DOM and is only hidden.
 */
export function Checkbox({ checked, onChange, label, disabled, title, className }: { checked: boolean; onChange: (checked: boolean) => void; label?: ReactNode; disabled?: boolean; title?: string; className?: string }) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={checked}
      disabled={disabled}
      title={title}
      onClick={(e) => {
        e.stopPropagation();
        onChange(!checked);
      }}
      className={cx('inline-flex items-center gap-2 text-left align-middle', className ?? 'text-[12px]', disabled && 'opacity-50')}
    >
      <span className={cx('flex h-[14px] w-[14px] shrink-0 items-center justify-center rounded-[3px] border', checked ? 'border-signal bg-signal text-on-signal' : 'border-strong bg-field')}>
        <Check size={11} strokeWidth={3.5} className={cx('pointer-events-none', !checked && 'invisible')} />
      </span>
      {label !== undefined && <span>{label}</span>}
    </button>
  );
}

/** One of a few, side by side. The chosen segment is inverted against the page. */
export function Segmented<T extends string>({
  options,
  value,
  onChange,
  label,
  small,
  className,
}: {
  options: { id: T; label: ReactNode; disabled?: boolean }[];
  value: T;
  onChange: (id: T) => void;
  /** What is being chosen, for assistive technology. */
  label: string;
  small?: boolean;
  className?: string;
}) {
  return (
    <div role="group" aria-label={label} className={cx('inline-flex shrink-0 overflow-hidden rounded-[5px] border border-strong', small ? 'h-6 text-[11px]' : 'h-[30px] text-[12px]', className)}>
      {options.map((option, i) => (
        <button
          key={option.id}
          type="button"
          aria-pressed={option.id === value}
          disabled={option.disabled}
          onClick={() => onChange(option.id)}
          className={cx(
            'whitespace-nowrap disabled:opacity-40',
            small ? 'px-2.5' : 'px-3',
            i > 0 && 'border-l border-strong',
            option.id === value ? 'bg-fg font-semibold text-bg' : 'text-muted hover:bg-hover hover:text-fg',
          )}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}

// ---------------------------------------------------------------- fields

const fieldClass = 'rounded-[5px] border border-strong bg-field font-mono text-fg placeholder:text-faint focus:border-wire focus:outline-none disabled:opacity-50';
const fieldSize = (small?: boolean) => (small ? 'h-6 text-[11px]' : 'h-[30px] text-[12px]');

/** `small` is the 24px size used in a top bar row. */
export function TextInput({ className, small, ...props }: ComponentProps<'input'> & { small?: boolean }) {
  return <input spellCheck={false} autoComplete="off" autoCorrect="off" {...props} className={cx(fieldClass, fieldSize(small), small ? 'px-2' : 'px-2.5', className)} />;
}

export function Select({ className, children, small, ...props }: ComponentProps<'select'> & { small?: boolean }) {
  return (
    <select {...props} className={cx(fieldClass, fieldSize(small), small ? 'px-1.5' : 'px-2', className)}>
      {children}
    </select>
  );
}

/** A toggle in a row of filters: inverted while on. */
export function FilterChip({ active, onClick, title, children }: { active: boolean; onClick: () => void; title?: string; children: ReactNode }) {
  return (
    <button
      type="button"
      aria-pressed={active}
      title={title}
      onClick={onClick}
      className={cx('h-6 shrink-0 rounded-[4px] border px-[9px] text-[11px] whitespace-nowrap', active ? 'border-fg bg-fg font-semibold text-bg' : 'border-strong text-muted hover:text-fg')}
    >
      {children}
    </button>
  );
}

/** A control with its label above it; the label is a real <label>, so clicking it reaches the control. */
export function Field({ label, children, hint, className }: { label: string; children: ReactNode; hint?: ReactNode; className?: string }) {
  return (
    <div className={cx('flex min-w-0 flex-col gap-1.5', className)}>
      <label className="flex min-w-0 flex-col gap-1.5 text-[11px] text-muted">
        {label}
        {children}
      </label>
      {hint && <div className="text-[11px] text-faint">{hint}</div>}
    </div>
  );
}

// ---------------------------------------------------------------- containers

export function Card({ className, ...props }: HTMLAttributes<HTMLDivElement>) {
  return <div {...props} className={cx('rounded-lg border border-line bg-panel', className)} />;
}

/**
 * `underline` is the row of an inspector's main tabs; `plain` the smaller mono row of
 * what a tab holds (headers, body, raw).
 */
export function Tabs<T extends string>({
  tabs,
  value,
  onChange,
  variant = 'plain',
  className,
  label,
  panelId,
}: {
  tabs: { id: T; label: ReactNode }[];
  value: T;
  onChange: (id: T) => void;
  variant?: 'underline' | 'plain';
  className?: string;
  /** What this row selects, for assistive technology. */
  label?: string;
  /** The panel these tabs control; also enables left/right arrow navigation. */
  panelId?: string;
}) {
  const tabId = (id: T) => (panelId ? `${panelId}-tab-${id}` : undefined);
  const onKeyDown = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    if (!panelId || tabs.length === 0 || (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft')) return;
    e.preventDefault();
    const at = tabs.findIndex((tab) => tab.id === value);
    const next = tabs[(at + (e.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length];
    onChange(next.id);
    document.getElementById(tabId(next.id)!)?.focus();
  };

  return (
    <div
      className={cx('flex items-center', variant === 'underline' ? 'gap-[18px] text-[12px]' : 'gap-3.5 font-mono text-[11px]', className)}
      role="tablist"
      aria-label={label}
      onKeyDown={onKeyDown}
    >
      {tabs.map((tab) => {
        const on = tab.id === value;
        return (
          <button
            key={tab.id}
            id={tabId(tab.id)}
            type="button"
            role="tab"
            aria-selected={on}
            aria-controls={panelId}
            tabIndex={panelId ? (on ? 0 : -1) : undefined}
            onClick={() => onChange(tab.id)}
            className={cx(
              'whitespace-nowrap',
              variant === 'underline' && 'h-[34px] border-b-2',
              variant === 'underline' && (on ? 'border-signal-dot' : 'border-transparent'),
              on ? 'font-semibold text-fg' : 'text-faint hover:text-fg',
            )}
          >
            {tab.label}
          </button>
        );
      })}
    </div>
  );
}

const openDialogs: { current: () => void }[] = [];

export function Dialog({ title, onClose, children, width = 880, footer }: { title: string; onClose: () => void; children: ReactNode; width?: number; footer?: ReactNode }) {
  // Dialogs can stack; Escape closes only the top one.
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    ref.current?.focus();
    const entry = closeRef;
    openDialogs.push(entry);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && openDialogs[openDialogs.length - 1] === entry) entry.current();
    };
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('keydown', onKey);
      openDialogs.splice(openDialogs.indexOf(entry), 1);
      if (previous?.isConnected) previous.focus();
    };
  }, []);

  const onKeyDown = (e: ReactKeyboardEvent<HTMLDivElement>) => {
    if (e.key !== 'Tab' || !ref.current) return;
    const focusable = [
      ...ref.current.querySelectorAll<HTMLElement>('a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'),
    ].filter((el) => el.getClientRects().length > 0);
    if (focusable.length === 0) {
      e.preventDefault();
      ref.current.focus();
      return;
    }
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (e.shiftKey && (document.activeElement === first || document.activeElement === ref.current)) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  };

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-scrim p-6" onMouseDown={onClose}>
      <div
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        tabIndex={-1}
        className="flex max-h-full flex-col overflow-hidden rounded-[10px] border border-strong bg-menu shadow-drop focus:outline-none"
        style={{ width, maxWidth: '100%' }}
        onMouseDown={(e) => e.stopPropagation()}
        onKeyDown={onKeyDown}
      >
        <div className="flex h-11 shrink-0 items-center justify-between border-b border-line pr-2 pl-4">
          <div className="text-[15px] font-semibold">{title}</div>
          <IconButton label="Close" onClick={onClose}>
            <X size={15} />
          </IconButton>
        </div>
        <div className="min-h-0 flex-1 overflow-auto">{children}</div>
        {footer && <div className="flex shrink-0 items-center gap-2 border-t border-line px-4 py-2.5">{footer}</div>}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------- rule list

/**
 * The left column of a tool's screen: its title, the switch for the whole tool, New,
 * one line on what the tool does, then its rules as `RuleRow`s. With the tool switched
 * off the rules dim, since none of them applies.
 */
export function RuleList({
  title,
  description,
  enabled,
  onEnabledChange,
  onNew,
  children,
}: {
  title: string;
  description: ReactNode;
  enabled: boolean;
  onEnabledChange: (enabled: boolean) => void;
  onNew: () => void;
  children: ReactNode;
}) {
  return (
    <nav aria-label={title} className="flex h-full w-[320px] shrink-0 flex-col border-r border-line bg-panel">
      <div className="flex items-center gap-2.5 px-4 pt-3.5 pb-2.5">
        <h1 className="min-w-0 flex-1 truncate text-[15px] font-semibold">{title}</h1>
        <Switch checked={enabled} onChange={onEnabledChange} label={enabled ? `${title}: on. Switch all of them off` : `${title}: off. Switch them on`} />
        <Button onClick={onNew} className="h-[26px] gap-[7px] px-[9px]">
          New <Kbd bare>⌘N</Kbd>
        </Button>
      </div>
      <p className="px-4 pb-3 text-[12px] text-muted">{description}</p>
      <div className={cx('min-h-0 flex-1 overflow-y-auto', !enabled && 'opacity-50')}>{children}</div>
    </nav>
  );
}

export function RuleRow({
  label,
  on,
  onToggle,
  selected,
  onSelect,
  match,
  target,
  count,
}: {
  /** Names the rule for assistive technology, e.g. "Mock GET api.example.com/v1/home". */
  label: string;
  on: boolean;
  onToggle: (on: boolean) => void;
  selected: boolean;
  onSelect: () => void;
  match: ReactNode;
  target: ReactNode;
  /** How often the rule applied among the captured flows, or its state. Shown as "off" while off. */
  count?: ReactNode;
}) {
  return (
    <div className={cx('flex items-start gap-2.5 border-t border-line px-4 py-2.5', selected ? 'bg-select' : 'hover:bg-hover')}>
      <Switch checked={on} onChange={onToggle} label={label} className="mt-px" />
      <button type="button" aria-current={selected || undefined} onClick={onSelect} className="flex min-w-0 flex-1 flex-col gap-[3px] text-left font-mono text-[12px]">
        <span className={cx('w-full truncate', on ? 'text-fg' : 'text-muted', selected && 'font-semibold')}>{match}</span>
        <span className="w-full truncate text-muted">
          <span className="mr-1.5 text-faint">→</span>
          {target}
        </span>
      </button>
      <span className="font-mono text-[11px] text-faint">{on ? count : 'off'}</span>
    </div>
  );
}

// ---------------------------------------------------------------- what came off the wire

/** Text colour of a trace line by its level. */
export const LEVEL_TEXT: Record<TraceLevel, string> = { debug: 'text-muted', info: 'text-fg', warn: 'text-warn', error: 'text-err' };

export function LevelBadge({ level }: { level: TraceLevel }) {
  return <span className={cx('font-mono text-[12px] font-semibold', LEVEL_TEXT[level])}>{level}</span>;
}

/** 2xx in the signal colour, 3xx in wire, 4xx and 5xx called out; nothing final yet (1xx, none) steps back. */
export function statusColor(status: number | null): string {
  if (status === null) return 'text-faint';
  if (status >= 500) return 'font-semibold text-err';
  if (status >= 400) return 'font-semibold text-warn';
  if (status >= 300) return 'text-wire';
  if (status >= 200) return 'text-signal-fg';
  return 'text-faint';
}

export function EmptyState({ children }: { children: ReactNode }) {
  return <div className="flex h-full items-center justify-center p-6 text-center text-faint">{children}</div>;
}
