import { motion } from "framer-motion";
import { pages, type PageId } from "../pages";
import { Tooltip } from "./Tooltip";

interface Props {
  active: PageId;
  onSelect: (id: PageId) => void;
}

export function NavRail({ active, onSelect }: Props) {
  return (
    <nav aria-label="Main" className="flex w-20 shrink-0 flex-col items-center gap-1 overflow-x-hidden overflow-y-auto border-r border-line bg-surface py-3">
      {pages.map(({ id, label, icon: Icon }, i) => {
        const selected = id === active;
        return (
          <Tooltip key={id} content={`${label} (Ctrl+${i + 1})`} side="right">
            <button
              type="button"
              onClick={() => onSelect(id)}
              aria-current={selected ? "page" : undefined}
              aria-keyshortcuts={`Control+${i + 1}`}
              className={`relative flex w-16 flex-col items-center gap-1 rounded-xl py-2 text-[11px] transition-colors ${
                selected ? "text-fg" : "text-muted hover:text-fg"
              }`}
            >
              {selected && (
                <motion.span
                  layoutId="nav-active"
                  className="absolute inset-0 rounded-xl bg-surface-2"
                  aria-hidden
                >
                  <span className="absolute inset-y-0 left-0 my-auto h-5 w-[3px] rounded-full bg-accent" />
                </motion.span>
              )}
              <Icon className="relative size-5" aria-hidden />
              <span className="relative">{label}</span>
            </button>
          </Tooltip>
        );
      })}
    </nav>
  );
}
