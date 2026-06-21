import { describe, expect, it } from "vitest";
import { transientStatusDuration } from "./status";

describe("reader status", () => {
  it("auto-hides reading mode confirmations", () => {
    expect(transientStatusDuration("已切换为翻页阅读")).toBe(1800);
    expect(transientStatusDuration("已切换为滚动阅读")).toBe(1800);
    expect(transientStatusDuration("正在朗读")).toBeNull();
  });
});
