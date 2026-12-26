// The current cycle of the data plan; the helper sends new numbers once a
// minute while they change.

import { api, onLanEvent } from "./api";
import { shared } from "./shared";
import type { DataPlan } from "./types";

const plan = shared<DataPlan>(api.dataPlan, (s) => {
  void onLanEvent((e) => {
    if (e.type === "data_plan") s.set(e.data);
  });
});

export const useDataPlan = plan.useValue;

/** Tells the helper what the provider counted; null goes back to our count. */
export async function correctDataUsed(used: number | null): Promise<void> {
  plan.set(await api.setDataUsed(used));
}
