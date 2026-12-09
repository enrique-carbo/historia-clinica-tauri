import { beforeEach, describe, expect, it } from "vitest";
import {
  DEFAULT_AUTO_LOCK_MINUTES,
  clampAutoLockMinutes,
  useAutoLockStore,
  withAutoLockSuspended,
} from "./useAutoLockStore";

function resetStore() {
  useAutoLockStore.setState({
    minutes: DEFAULT_AUTO_LOCK_MINUTES,
    suspendCount: 0,
  });
}

describe("useAutoLockStore", () => {
  beforeEach(resetStore);

  it("clampea los minutos a un rango razonable", () => {
    expect(clampAutoLockMinutes(0)).toBe(1);
    expect(clampAutoLockMinutes(999)).toBe(60);
    expect(clampAutoLockMinutes(Number.NaN)).toBe(DEFAULT_AUTO_LOCK_MINUTES);
    expect(clampAutoLockMinutes(12.6)).toBe(13);
  });

  it("persiste el valor clampeado", () => {
    useAutoLockStore.getState().setMinutes(0);
    expect(useAutoLockStore.getState().minutes).toBe(1);
    useAutoLockStore.getState().setMinutes(30);
    expect(useAutoLockStore.getState().minutes).toBe(30);
  });

  it("suspende y reanuda operaciones largas sin quedar en negativo", () => {
    const store = useAutoLockStore.getState();
    store.suspend();
    store.suspend();
    expect(useAutoLockStore.getState().suspendCount).toBe(2);
    store.resume();
    expect(useAutoLockStore.getState().suspendCount).toBe(1);
    store.resume();
    store.resume();
    expect(useAutoLockStore.getState().suspendCount).toBe(0);
  });

  it("withAutoLockSuspended libera la suspensión aunque la operación falle", async () => {
    await expect(
      withAutoLockSuspended(async () => {
        expect(useAutoLockStore.getState().suspendCount).toBe(1);
        throw new Error("boom");
      }),
    ).rejects.toThrow("boom");
    expect(useAutoLockStore.getState().suspendCount).toBe(0);
  });
});
