import { describe, expect, it } from "vitest";
import { validatePairingCode } from "./sync-state";

describe("sync pairing validation", () => {
  it("accepts exactly six digits", () => {
    expect(validatePairingCode("123456")).toBe(true);
    expect(validatePairingCode("12345")).toBe(false);
    expect(validatePairingCode("12a456")).toBe(false);
  });
});
