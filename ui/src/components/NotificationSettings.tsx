import { SettingSwitch } from "./SettingRow";

/** What Lanhawk may interrupt the user for. */
export function NotificationSettings() {
  return (
    <>
      <SettingSwitch
        name="notify_new_device"
        label="New devices"
        hint="When something joins your network for the first time."
      />
      <SettingSwitch
        name="notify_untrusted"
        label="Untrusted devices"
        hint="When a device you haven't trusted comes back online."
      />
      <SettingSwitch
        name="notify_internet"
        label="Internet outages"
        hint="When the connection drops, and when it is back."
      />
      <SettingSwitch
        name="notify_data_limit"
        label="Data plan"
        hint="When 80% and 100% of your monthly limit are used."
      />
    </>
  );
}
