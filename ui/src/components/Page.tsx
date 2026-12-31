/** Surface framing without inner padding, for tables, maps and custom panels. */
export const cardSurface = "rounded-card border border-line bg-surface shadow-card";

/** The frame of a panel. */
export const card = `${cardSurface} p-5`;

/** The look of text inputs and selects. */
export const field =
  "rounded-lg border border-edge bg-surface-2 px-3 py-2 text-sm select-text placeholder:text-muted disabled:opacity-60";

interface Props {
  title: string;
  text?: React.ReactNode;
  /** Filters and buttons beside the title. */
  controls?: React.ReactNode;
  children: React.ReactNode;
}

/** A page: its heading, one sentence, its controls, and the content. */
export function Page({ title, text, controls, children }: Props) {
  return (
    <section aria-labelledby="page-title" className="flex flex-col gap-6">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 id="page-title" className="text-2xl font-semibold tracking-tight">
            {title}
          </h1>
          {text && <p className="mt-1 text-muted">{text}</p>}
        </div>
        {controls && <div className="flex flex-wrap items-center gap-3">{controls}</div>}
      </div>
      {children}
    </section>
  );
}
