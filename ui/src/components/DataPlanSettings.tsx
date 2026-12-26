import { SettingInput, SettingSelect } from "./SettingRow";

const DAYS = Array.from({ length: 31 }, (_, i) => [i + 1, `Day ${i + 1}`] as const);

/** The limit and the day the provider starts a new period. */
export function DataPlanSettings() {
  return (
    <>
      <SettingInput
        name="data_limit_gb"
        label="Monthly limit"
        hint="Leave it empty if your plan has no limit."
        parse={Number}
        unit="GB"
        type="number"
        inputMode="numeric"
        min={1}
        max={100_000}
        step={1}
        placeholder="None"
        className="w-28"
      />
      <SettingSelect
        name="data_cycle_day"
        label="Starts over on"
        hint="In shorter months, on the last day."
        options={DAYS}
      />
    </>
  );
}
