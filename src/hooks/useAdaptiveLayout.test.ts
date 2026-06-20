import { describe, expect, it } from "vitest";
import { layoutForWidth } from "./useAdaptiveLayout";

describe("layoutForWidth", () => {
  it("uses the agreed phone and tablet breakpoints", () => {
    expect(layoutForWidth(599)).toBe("phone");
    expect(layoutForWidth(600)).toBe("tablet");
    expect(layoutForWidth(839)).toBe("tablet");
    expect(layoutForWidth(840)).toBe("tablet-wide");
  });
});
