import { afterEach, describe, expect, it, vi } from "vitest";
import { renderHook } from "@testing-library/react";
import {
  registerBackHandler,
  resetBackHandlersForTests,
  triggerBackForTests,
  useBackHandler,
} from "./backButton";

const { onBackButtonPressMock } = vi.hoisted(() => ({
  onBackButtonPressMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/app", () => ({
  onBackButtonPress: onBackButtonPressMock,
}));

afterEach(() => {
  resetBackHandlersForTests();
  onBackButtonPressMock.mockReset();
});

describe("backButton (Android atrás)", () => {
  it("sin handlers no consume el botón atrás", () => {
    expect(triggerBackForTests()).toBe(false);
  });

  it("resuelve el handler en orden LIFO y desapila al desregistrar", () => {
    const calls: string[] = [];
    const remove1 = registerBackHandler(() => calls.push("primero"));
    const remove2 = registerBackHandler(() => calls.push("segundo"));

    expect(triggerBackForTests()).toBe(true);
    expect(calls).toEqual(["segundo"]);

    remove2();
    expect(triggerBackForTests()).toBe(true);
    expect(calls).toEqual(["segundo", "primero"]);

    remove1();
    expect(triggerBackForTests()).toBe(false);
    // Desregistrar dos veces es inocuo.
    remove1();
  });

  it("useBackHandler registra solo cuando enabled=true", () => {
    const handler = vi.fn();
    const { rerender, unmount } = renderHook(
      ({ enabled }) => useBackHandler(handler, enabled),
      { initialProps: { enabled: false } },
    );

    expect(triggerBackForTests()).toBe(false);
    rerender({ enabled: true });
    expect(triggerBackForTests()).toBe(true);
    expect(handler).toHaveBeenCalledTimes(1);

    unmount();
    expect(triggerBackForTests()).toBe(false);
  });

  it("en Android registra el listener nativo y lo desregistra al vaciar el stack", async () => {
    const unregister = vi.fn();
    onBackButtonPressMock.mockResolvedValue({ unregister });
    const userAgent = Object.getOwnPropertyDescriptor(
      navigator,
      "userAgent",
    );
    Object.defineProperty(navigator, "userAgent", {
      configurable: true,
      value: "Mozilla/5.0 (Linux; Android 14; Pixel Tablet)",
    });

    try {
      const handler = vi.fn();
      const remove = registerBackHandler(handler);
      await Promise.resolve();
      expect(onBackButtonPressMock).toHaveBeenCalledTimes(1);

      // Simula el callback nativo.
      const nativeCallback = onBackButtonPressMock.mock.calls[0][0] as () => void;
      nativeCallback();
      expect(handler).toHaveBeenCalledTimes(1);

      remove();
      expect(unregister).toHaveBeenCalled();
    } finally {
      if (userAgent) {
        Object.defineProperty(navigator, "userAgent", userAgent);
      }
    }
  });
});
