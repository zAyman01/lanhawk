// Alerts and outages of the last year, live.

import { applyActivity, type Activity } from "./activityLog";
import { api, onLanEvent } from "./api";
import { DAY } from "./format";
import { shared } from "./shared";

/** The longest period the Activity page offers. */
export const ACTIVITY_DAYS = 365;

const activity = shared<Activity>(
  async () => {
    const to = Date.now();
    const from = to - ACTIVITY_DAYS * DAY;
    const [alerts, outages] = await Promise.all([api.alerts(from, to), api.outages(from, to)]);
    return { alerts, outages };
  },
  (s) => {
    void onLanEvent((e) => s.update((a) => applyActivity(a, e)));
  },
);

export const useActivity = activity.useValue;
