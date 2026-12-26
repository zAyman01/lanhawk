import { SettingSelect } from "./SettingRow";

const SCHEDULE = [
  [null, "Off"],
  [1, "Every hour"],
  [3, "Every 3 hours"],
  [6, "Every 6 hours"],
  [12, "Every 12 hours"],
  [24, "Every day"],
] as const;

/** How often the service tests the speed by itself. */
export function SpeedSchedule() {
  return (
    <SettingSelect
      name="speedtest_every_hours"
      label="Automatic speed tests"
      hint="Each test uses real data on your connection."
      options={SCHEDULE}
    />
  );
}
