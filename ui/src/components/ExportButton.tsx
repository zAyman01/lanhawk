import { Download } from "lucide-react";
import { csv, localStamp, type Cell } from "../csv";
import { Button } from "./Button";
import { Tooltip } from "./Tooltip";

interface Props {
  /** File name without its date and ending, e.g. "devices". */
  name: string;
  header: readonly string[];
  /** Read when the button is pressed. */
  rows: () => (readonly Cell[])[];
  disabled?: boolean;
}

/** Saves a table as a CSV file in the Downloads folder. */
export function ExportButton({ name, header, rows, disabled }: Props) {
  const save = () => {
    const url = URL.createObjectURL(new Blob([csv(header, rows())], { type: "text/csv;charset=utf-8" }));
    const link = document.createElement("a");
    link.href = url;
    link.download = `lanhawk-${name}-${localStamp(Date.now()).slice(0, 10)}.csv`;
    link.click();
    // The download has its own copy once it began.
    window.setTimeout(() => URL.revokeObjectURL(url), 10_000);
  };
  return (
    <Tooltip content="Saves a CSV file in your Downloads folder" side="bottom">
      <Button onClick={save} disabled={disabled}>
        <Download className="size-4" aria-hidden />
        Export
      </Button>
    </Tooltip>
  );
}
