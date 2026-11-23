import { motion } from "framer-motion";
import { pages, type PageId } from "../pages";

interface Props {
  active: PageId;
  onSelect: (id: PageId) => void;
}

export function NavRail({ active, onSelect }: Props) {
  return (
    <nav aria-label="Main" className="flex w-20 shrink-0 flex-col items-center gap-1 border-r border-line bg-surface py-4">
      <div className="mb-4 grid size-10 place-items-center rounded-xl bg-accent/15 font-bold text-accent" aria-hidden>
        L
      </div>
      {pages.map(({ id, label, icon: Icon }) => {
        const selected = id === active;
        return (
          <button
            key={id}
            type="button"
            onClick={() => onSelect(id)}
            aria-current={selected ? "page" : undefined}
            className={`relative flex w-16 flex-col items-center gap-1 rounded-xl py-2 text-[11px] transition-colors ${
              selected ? "text-fg" : "text-muted hover:text-fg"
            }`}
          >
            {selected && (
              <motion.span
                layoutId="nav-active"
                className="absolute inset-0 rounded-xl bg-surface-2"
                aria-hidden
              />
            )}
            <Icon className="relative size-5" aria-hidden />
            <span className="relative">{label}</span>
          </button>
        );
      })}
    </nav>
  );
}
