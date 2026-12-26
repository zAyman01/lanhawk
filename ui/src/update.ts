// Update status, pushed by `lanhawk://update`.

import { api, onUpdate } from "./api";
import { shared } from "./shared";
import type { UpdateStatus } from "./types";

const status = shared<UpdateStatus>(api.updateStatus, (s) => {
  void onUpdate(s.set);
});

export const useUpdate = status.useValue;
