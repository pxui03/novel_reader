import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

describe("mobile safe areas", () => {
  it("keeps the bookmark close button below the status bar", () => {
    const css = readFileSync(new URL("./styles.css", import.meta.url), "utf8");
    expect(css).toMatch(/bookmark-sheet>header\{[^}]*safe-area-inset-top/);
  });
});
