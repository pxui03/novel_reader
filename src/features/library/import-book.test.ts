import { describe, expect, it } from "vitest";
import { performBookImport } from "./import-book";

describe("book import", () => {
  it("reports document picker failures", async () => {
    const messages: string[] = [];
    const result = await performBookImport(
      async () => { throw new Error("Only TXT and EPUB files are supported"); },
      async () => ({ id: 1 } as never),
      message => messages.push(message),
    );
    expect(result).toBeNull();
    expect(messages.at(-1)).toContain("导入失败");
  });
});
