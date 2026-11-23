/** Top status bar. Values are placeholders until the helper IPC lands in M1. */
export function StatusBar() {
  return (
    <header className="flex h-12 shrink-0 items-center gap-6 border-b border-line px-8 text-sm text-muted">
      <Status label="Internet" value="Unknown" />
      <Status label="Helper" value="Not connected" />
      <Status label="Router" value="Not detected" />
    </header>
  );
}

function Status({ label, value }: { label: string; value: string }) {
  return (
    <span className="flex items-center gap-2">
      <span className="size-2 rounded-full bg-muted" aria-hidden />
      {label}: <span className="text-fg">{value}</span>
    </span>
  );
}
