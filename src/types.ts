export type Book = {
  id: number; title: string; author: string | null; coverData: string | null;
  format: "txt" | "epub"; chapterCount: number; progress: number; updatedAt: string;
  fingerprint: string | null;
};

export type Chapter = {
  id: number; bookId: number; title: string; position: number; content: string;
  narrationInstruction: string | null;
  fingerprint: string | null;
};

export type Bookmark = { id: number; bookId: number; chapterId: number; offset: number; label: string; createdAt: string };
export type PlaybackState = {
  bookId: number; chapterId: number; paragraphIndex: number; chapterProgress: number;
  readingMode: "scroll" | "page"; segmentIndex: number; segmentTime: number; speed: number;
};
export type Segment = { index: number; text: string; startParagraph: number; endParagraph: number; startChar: number; endChar: number; cacheKey: string; cached: boolean };
export type Voice = "冰糖" | "茉莉" | "苏打" | "白桦" | "Mia" | "Chloe" | "Milo" | "Dean";

export type AppSettings = {
  voice: Voice; narrationPreset: string; customInstruction: string; fontSize: number;
  lineHeight: number; pageWidth: number; theme: "light" | "dark"; cacheLimitMb: number;
  consented: boolean;
};

export const DEFAULT_SETTINGS: AppSettings = {
  voice: "冰糖", narrationPreset: "natural", customInstruction: "", fontSize: 20,
  lineHeight: 1.9, pageWidth: 720, theme: "light", cacheLimitMb: 2048, consented: false
};

export const PRESETS: Record<string, string> = {
  natural: "自然、沉浸的有声书旁白。语速从容，停顿清晰，不过度表演。",
  gentle: "温柔、松弛地讲述，声音亲近，情绪细腻，句尾自然收住。",
  suspense: "克制而有悬念，适当压低声音，关键情节前稍作停顿。",
  heroic: "有力量和画面感，节奏明快，情绪饱满但不喊叫。"
};
