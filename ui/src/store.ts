// Live device list and helper state.

import { api, onHelperState, onLanEvent } from "./api";
import { applyEvent, withDevice, withoutDevice } from "./devices";
import { shared } from "./shared";
import type { Device, HelperState } from "./types";

const NONE: Device[] = [];
const CONNECTING: HelperState = { type: "connecting" };

const devices = shared<Device[]>(api.listDevices, (s) => {
  void onLanEvent((e) => s.update((list) => applyEvent(list, e)));
});

const helper = shared<HelperState>(api.helperState, (s) => {
  void onHelperState(s.set);
});

export const useDevices = (): Device[] => devices.useValue() ?? NONE;

export const useHelperState = (): HelperState => helper.useValue() ?? CONNECTING;

/** Applies a device returned by a command before its event arrives. */
export const upsertDevice = (d: Device) => devices.update((list) => withDevice(list, d));

/** Drops a device merged away or forgotten, before its event arrives. */
export const removeDevice = (id: number) => devices.update((list) => withoutDevice(list, id));
