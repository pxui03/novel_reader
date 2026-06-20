import { describe, expect, it } from "vitest";
import { shouldSyncOnVisibility, validatePairingCode } from "./sync-state";

describe("sync pairing validation", () => {
  it("accepts exactly six digits", () => {
    expect(validatePairingCode("123456")).toBe(true);
    expect(validatePairingCode("12345")).toBe(false);
    expect(validatePairingCode("12a456")).toBe(false);
  });
});

describe("sync lifecycle", () => {
  it("syncs only when the app returns to the foreground", () => {
    expect(shouldSyncOnVisibility("visible")).toBe(true);
    expect(shouldSyncOnVisibility("hidden")).toBe(false);
  });
});
