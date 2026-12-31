import { useEffect, useId, useLayoutEffect, useRef } from "react";

interface Props {
  title: string;
  /** Called on Escape and, unless `keepOpen`, on a click outside. */
  onClose: () => void;
  /**
   * For content to read: a click outside does not close it, and the heading has
   * the focus first instead of a button that Enter would press.
   */
  keepOpen?: boolean;
  /** Width and other classes of the box. */
  className?: string;
  children: React.ReactNode;
}

/**
 * A native modal dialog: it keeps the focus inside, makes the page behind it
 * inert, and gives the focus back when it goes away.
 */
export function Dialog({ title, onClose, keepOpen = false, className = "w-[28rem]", children }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const shown = useRef(title);
  const id = useId();

  // Closes before the element leaves the page: only then does the browser give
  // the focus back.
  useLayoutEffect(() => {
    const d = dialog.current;
    d?.showModal();
    return () => d?.close();
  }, []);

  // A new title means new content: it is read from the top.
  useEffect(() => {
    if (shown.current !== title) heading.current?.focus();
    shown.current = title;
  }, [title]);

  return (
    <dialog
      ref={dialog}
      aria-labelledby={id}
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      // Keys pressed here are not meant for the page behind.
      onKeyDown={(e) => e.stopPropagation()}
      onMouseDown={(e) => !keepOpen && e.target === e.currentTarget && onClose()}
      className={`lh-dialog m-auto max-w-[calc(100vw-4rem)] rounded-card border border-line bg-surface p-0 text-fg shadow-popover backdrop:bg-black/60 ${className}`}
    >
      {/* Scrolls here, not in the dialog itself, where a press on the scroll bar would count as outside. */}
      <div className="flex max-h-[calc(100dvh-4rem)] flex-col overflow-auto p-6">
        <h2 id={id} ref={heading} tabIndex={keepOpen ? -1 : undefined} className="text-xl font-semibold outline-none">
          {title}
        </h2>
        {children}
      </div>
    </dialog>
  );
}
