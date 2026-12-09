import { describe, expect, it } from "vitest";
import { computeAutoLockAction } from "./useAutoLock";

const MINUTE = 60_000;
const TIMEOUT = 15 * MINUTE;
const WARNING = 60_000;

describe("computeAutoLockAction", () => {
  it("no hace nada mientras el usuario está activo", () => {
    expect(computeAutoLockAction(0, TIMEOUT, WARNING)).toBe("none");
    expect(computeAutoLockAction(5 * MINUTE, TIMEOUT, WARNING)).toBe("none");
  });

  it("avisa en el último minuto", () => {
    expect(computeAutoLockAction(14 * MINUTE, TIMEOUT, WARNING)).toBe(
      "warning",
    );
    expect(computeAutoLockAction(14 * MINUTE + 59_000, TIMEOUT, WARNING)).toBe(
      "warning",
    );
  });

  it("bloquea al alcanzar el timeout", () => {
    expect(computeAutoLockAction(TIMEOUT, TIMEOUT, WARNING)).toBe("lock");
    expect(computeAutoLockAction(TIMEOUT + 1_000, TIMEOUT, WARNING)).toBe(
      "lock",
    );
  });
});
