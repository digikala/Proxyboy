import { forwardRef, type ComponentProps, type ReactNode } from 'react';
import { cx } from '../../components/ui';
import { useUi } from '../../store/ui';

/**
 * The 24px, 11px button inside a card. `Button` has no size that is both (its `sm` is
 * 12px type, its `xs` 22px high), and `cx` does not merge class names, so overriding one
 * of its sizes would leave two heights fighting in the stylesheet.
 */
export function CardButton({ variant = 'ghost', className, type = 'button', ...props }: ComponentProps<'button'> & { variant?: 'ghost' | 'signal' }) {
  return (
    <button
      {...props}
      type={type}
      className={cx(
        'inline-flex h-6 shrink-0 items-center justify-center rounded-[5px] border px-2.5 text-[11px] whitespace-nowrap disabled:opacity-40',
        variant === 'ghost' && 'border-strong bg-transparent text-muted hover:bg-hover hover:text-fg',
        variant === 'signal' && 'border-signal-line bg-transparent text-signal-fg hover:bg-signal-bg',
        className,
      )}
    />
  );
}

/** One of the four cards. The heading takes the focus when the screen is asked for this card. */
export const ConnectCard = forwardRef<HTMLHeadingElement, { title: string; aside?: ReactNode; action?: ReactNode; children: ReactNode }>(function ConnectCard({ title, aside, action, children }, ref) {
  return (
    <section aria-label={title} className="flex min-w-0 scroll-mt-5 flex-col gap-3 rounded-lg border border-line bg-panel p-4">
      <div className="flex min-h-6 items-center gap-2">
        <h2 ref={ref} tabIndex={-1} className="min-w-0 flex-1 text-[14px] font-semibold focus:outline-none">
          {title}
        </h2>
        {aside && <span className="font-mono text-[11px] text-faint">{aside}</span>}
        {action}
      </div>
      {children}
    </section>
  );
});

/** The sentence at the foot of a card, pushed to the bottom so the four notes line up. */
export function CardNote({ children }: { children: ReactNode }) {
  return <p className="mt-auto text-[12px] text-pretty text-muted">{children}</p>;
}

/** A failure, in words the host gave. */
export function ErrorLine({ children }: { children: ReactNode }) {
  return (
    <p role="alert" className="selectable text-[12px] break-words text-err">
      {children}
    </p>
  );
}

export function copyText(text: string, done: string): void {
  const toast = useUi.getState().showToast;
  void navigator.clipboard.writeText(text).then(
    () => toast(done),
    () => toast('Could not copy to the clipboard'),
  );
}
