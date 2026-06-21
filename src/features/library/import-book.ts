import type { Book } from "../../types";

export async function performBookImport(
  select: () => Promise<string | null>,
  importBook: (path: string) => Promise<Book>,
  setStatus: (message: string) => void,
): Promise<Book | null> {
  try {
    const selected = await select();
    if (!selected) return null;
    setStatus("正在整理书页…");
    return await importBook(selected);
  } catch (error) {
    setStatus(`导入失败：${error}`);
    return null;
  }
}
