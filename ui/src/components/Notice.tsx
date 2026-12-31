/** Centred message where data would be. */
export function Notice({ children }: { children: React.ReactNode }) {
  return (
    <div className="flex flex-col items-center gap-3 rounded-card border border-dashed border-line bg-surface p-12 text-center text-muted shadow-card">
      {children}
    </div>
  );
}
