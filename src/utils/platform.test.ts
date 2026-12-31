import { afterEach, describe, expect, it } from "vitest";
import { isMobilePlatform } from "./platform";

const original = Object.getOwnPropertyDescriptor(navigator, "userAgent");

function setUA(value: string) {
  Object.defineProperty(navigator, "userAgent", {
    configurable: true,
    value,
  });
}

afterEach(() => {
  if (original) Object.defineProperty(navigator, "userAgent", original);
});

describe("isMobilePlatform", () => {
  it("detecta Android e iOS", () => {
    setUA("Mozilla/5.0 (Linux; Android 14; Pixel Tablet) AppleWebKit/537.36");
    expect(isMobilePlatform()).toBe(true);
    setUA("Mozilla/5.0 (iPad; CPU OS 17_0 like Mac OS X)");
    expect(isMobilePlatform()).toBe(true);
  });

  it("no marca desktop Linux/Windows", () => {
    setUA("Mozilla/5.0 (X11; Linux x86_64)");
    expect(isMobilePlatform()).toBe(false);
    setUA("Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
    expect(isMobilePlatform()).toBe(false);
  });
});
