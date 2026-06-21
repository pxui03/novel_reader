import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  Bookmark as BookmarkIcon, BookOpen, BookOpenText, ChevronLeft, ChevronRight, Clock3,
  Download, Headphones, Menu, Moon, MoreHorizontal, Pause, Play, Plus,
  RefreshCw, Rows3, Search, Settings as SettingsIcon, SkipBack, SkipForward, Sun, Trash2, Volume2, X
} from "lucide-react";
import { backend } from "./lib/backend";
import { player } from "./lib/audio";
import type { AppSettings, Book, Bookmark, Chapter, PlaybackState, Segment, Voice } from "./types";
import { DEFAULT_SETTINGS, PRESETS } from "./types";
import { useAdaptiveLayout } from "./hooks/useAdaptiveLayout";
import { BottomNavigation } from "./features/navigation/BottomNavigation";
import { NavigationRail } from "./features/navigation/NavigationRail";
import { SyncCenter } from "./features/sync/SyncCenter";
import { shouldSyncOnVisibility } from "./features/sync/sync-state";
import { performBookImport } from "./features/library/import-book";
import { transientStatusDuration } from "./features/reader/status";

const VOICES: Voice[] = ["冰糖", "茉莉", "苏打", "白桦", "Mia", "Chloe", "Milo", "Dean"];
type ReadingMode = "scroll" | "page";
const DEMO_MODE = import.meta.env.DEV && new URLSearchParams(location.search).has("reader-test");
const DEMO_CHAPTERS: Chapter[] = [
  { id: 101, bookId: 1, title: "第一章 雨停以前", position: 0, narrationInstruction: null, fingerprint: null, content: [
    "雨从檐角落下来，沿着青石板的缝隙，慢慢汇成一条细流。",
    "林晚把书翻到折角处。她记得上次停在这里，也记得窗外那盏迟迟没有熄灭的灯。",
    "远处传来列车的声音，先是一点轻微的震动，而后穿过整座安静的城。",
    "【注释】青石板：传统建筑中常见的铺地石材，此处用来强调雨夜的清冷质感。",
    "她在页边写下一句话：有些故事并不急着抵达结尾。",
    "风从半开的窗缝里进来，带着潮湿泥土和旧木头的气味。",
    "街角的店铺依次熄灯，招牌最后闪了两下，整条街便只剩雨声。",
    "她想起许多年前的那个下午，也是这样一场漫长而安静的雨。",
    "桌上的茶已经凉了，杯沿留下浅浅的水痕，像一个没有写完的句号。",
    "列车驶远以后，房间重新安静下来，连钟摆的声音都显得格外清楚。",
    "她把信封放进书里，又在扉页上写下日期，仿佛这样便能留住这一晚。",
    "雨势渐渐变小，屋檐下的水珠开始一滴一滴地落，间隔越来越长。",
    "天边出现一线很淡的灰白色，城市正在雨雾背后慢慢醒来。",
    "她合上书，披上外套，确认钥匙仍在口袋里。",
    "等雨停了，我们就出发。"
  ].join("\n\n") },
  { id: 102, bookId: 1, title: "第二章 清晨来信", position: 1, narrationInstruction: null, fingerprint: null, content: "第二天清晨，信从门缝里滑了进来。\n\n信封上没有署名，只有一枚淡蓝色邮戳。" }
];

function App() {
  const adaptiveLayout = useAdaptiveLayout();
  const [books, setBooks] = useState<Book[]>([]);
  const [book, setBook] = useState<Book | null>(null);
  const [syncOpen, setSyncOpen] = useState(false);
  const [chapters, setChapters] = useState<Chapter[]>([]);
  const [chapter, setChapter] = useState<Chapter | null>(null);
  const [segments, setSegments] = useState<Segment[]>([]);
  const [segmentIndex, setSegmentIndex] = useState(0);
  const [readingParagraph, setReadingParagraph] = useState(0);
  const [chapterProgress, setChapterProgress] = useState(0);
  const [readingMode, setReadingMode] = useState<ReadingMode>("scroll");
  const [narrationMode, setNarrationMode] = useState(false);
  const [settings, setSettings] = useState<AppSettings>(DEFAULT_SETTINGS);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [bookmarksOpen, setBookmarksOpen] = useState(false);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [isPlaying, setPlaying] = useState(false);
  const [hasQueuedAudio, setHasQueuedAudio] = useState(false);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState("阅读模式");
  const [query, setQuery] = useState("");
  const [bookmarks, setBookmarks] = useState<Bookmark[]>([]);
  const [hasKey, setHasKey] = useState(false);
  const [sleepMinutes, setSleepMinutes] = useState(0);
  const [playbackSpeed, setPlaybackSpeed] = useState(1);
  const [restoreRequest, setRestoreRequest] = useState(0);

  const readerRef = useRef<HTMLElement>(null);
  const copyRef = useRef<HTMLDivElement>(null);
  const restoringRef = useRef(false);
  const pendingParagraphRef = useRef<number | null>(null);
  const suppressReadingEventsUntilRef = useRef(0);
  const saveTimer = useRef<number | undefined>(undefined);
  const syncTimer = useRef<number | undefined>(undefined);
  const sleepTimer = useRef<number | undefined>(undefined);
  const playRun = useRef(0);

  const paragraphs = useMemo(() => chapter?.content.split(/\n{2,}/).map(x => x.trim()).filter(Boolean) || [], [chapter]);
  const activeSegment = segments[segmentIndex];
  const wholeBookPercent = chapters.length && chapter
    ? Math.min(100, Math.max(0, ((chapter.position + chapterProgress) / chapters.length) * 100))
    : 0;

  const refreshBooks = useCallback(async () => setBooks(await backend.listBooks()), []);

  useEffect(() => {
    Promise.all([refreshBooks(), backend.getSettings(), backend.hasApiKey()]).then(([, saved, key]) => {
      const merged = { ...DEFAULT_SETTINGS, ...saved };
      setSettings(merged); setHasKey(key); document.documentElement.dataset.theme = merged.theme;
    }).catch(() => {
      if (DEMO_MODE) {
        const demoBook: Book = { id: 1, title: "雨停以前", author: "测试作者", coverData: null, format: "epub", chapterCount: 2, progress: .18, updatedAt: new Date().toISOString(), fingerprint: null };
        setBooks([demoBook]); setBook(demoBook); setChapters(DEMO_CHAPTERS); setChapter(DEMO_CHAPTERS[0]);
        setBookmarks([{ id: 1, bookId: 1, chapterId: 101, offset: 3, label: "第一章 · 第 4 段", createdAt: new Date().toISOString() }]);
        setStatus("交互测试模式");
      } else setStatus("网页预览模式 · 桌面版将连接本地书库");
    });
  }, [refreshBooks]);

  useEffect(() => {
    const syncOnForeground = () => {
      if (!shouldSyncOnVisibility(document.visibilityState)) return;
      backend.syncProgressNow().then(refreshBooks).catch(() => undefined);
    };
    document.addEventListener("visibilitychange", syncOnForeground);
    return () => document.removeEventListener("visibilitychange", syncOnForeground);
  }, [refreshBooks]);

  useEffect(() => {
    player.onEnded = () => {
      setPlaying(false); setHasQueuedAudio(false); setBusy(false); setStatus("本章朗读完毕");
    };
    return () => { player.onEnded = undefined; };
  }, []);

  useEffect(() => {
    const delay = transientStatusDuration(status);
    if (delay === null) return;
    const timer = window.setTimeout(() => setStatus(""), delay);
    return () => window.clearTimeout(timer);
  }, [status]);

  const scrollToParagraph = useCallback((index: number, smooth = false, holdMs?: number) => {
    const element = document.querySelector<HTMLElement>(`[data-paragraph="${Math.max(0, index)}"]`);
    if (!element) return;
    restoringRef.current = true;
    if (readingMode === "page" && copyRef.current) {
      if (readerRef.current) readerRef.current.scrollTop = 0;
      const rootRect = copyRef.current.getBoundingClientRect(); const elementRect = element.getBoundingClientRect();
      copyRef.current.scrollTo({ left: Math.max(0, copyRef.current.scrollLeft + elementRect.left - rootRect.left - 8), behavior: smooth ? "smooth" : "auto" });
    } else if (readerRef.current) {
      const rootRect = readerRef.current.getBoundingClientRect(); const elementRect = element.getBoundingClientRect();
      readerRef.current.scrollTo({ top: Math.max(0, readerRef.current.scrollTop + elementRect.top - rootRect.top - 108), behavior: smooth ? "smooth" : "auto" });
    }
    window.setTimeout(() => { restoringRef.current = false; }, holdMs ?? (smooth ? 450 : 120));
  }, [readingMode]);

  useEffect(() => {
    if (!chapter) return;
    const target = pendingParagraphRef.current ?? readingParagraph;
    restoringRef.current = true; setReadingParagraph(target);
    const frame = requestAnimationFrame(() => { scrollToParagraph(target); pendingParagraphRef.current = null; });
    return () => cancelAnimationFrame(frame);
    // restoreRequest deliberately retriggers restoration for bookmarks in the same chapter.
  }, [chapter?.id, readingMode, restoreRequest]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    player.onSegment = (index) => {
      const current = segments[index];
      if (!current || !book || !chapter) return;
      const paragraph = paragraphs[current.startParagraph] || "";
      const paragraphLength = Array.from(paragraph).length;
      const withinParagraph = paragraphLength ? current.startChar / paragraphLength : 0;
      const progress = paragraphs.length ? (current.startParagraph + withinParagraph) / paragraphs.length : 0;
      setSegmentIndex(index); setReadingParagraph(current.startParagraph); setChapterProgress(progress);
      scrollToParagraph(current.startParagraph, true);
      window.setTimeout(() => {
        const active = document.querySelector<HTMLElement>(".speaking-inline"); if (!active) return;
        restoringRef.current = true; suppressReadingEventsUntilRef.current = Date.now() + 500;
        if (readingMode === "page" && copyRef.current) { const root=copyRef.current.getBoundingClientRect(),rect=active.getBoundingClientRect(); copyRef.current.scrollTo({left:Math.max(0,copyRef.current.scrollLeft+rect.left-root.left-8),behavior:"smooth"}); }
        else if (readerRef.current) { const root=readerRef.current.getBoundingClientRect(),rect=active.getBoundingClientRect(); readerRef.current.scrollTo({top:Math.max(0,readerRef.current.scrollTop+rect.top-root.top-125),behavior:"smooth"}); }
        window.setTimeout(()=>{restoringRef.current=false;},500);
      }, 0);
      backend.saveProgress({ bookId: book.id, chapterId: chapter.id, paragraphIndex: current.startParagraph,
        chapterProgress: progress, readingMode, segmentIndex: index, segmentTime: 0, speed: playbackSpeed }).catch(() => {});
      setStatus(`正在朗读 · 第 ${current.startParagraph + 1} 段`);
    };
    return () => { player.onSegment = undefined; };
  }, [segments, book, chapter, paragraphs.length, readingMode, playbackSpeed, scrollToParagraph]);

  const selectBook = useCallback(async (next: Book) => {
    await backend.syncProgressNow().catch(() => undefined);
    const [items, marks, progress] = await Promise.all([
      backend.chapters(next.id), backend.bookmarks(next.id), backend.loadProgress(next.id)
    ]);
    setBook(next); setChapters(items); setBookmarks(marks); setNarrationMode(false);
    const selected = items.find(c => c.id === progress?.chapterId) || items[0] || null;
    pendingParagraphRef.current = progress?.paragraphIndex || 0; setReadingParagraph(progress?.paragraphIndex || 0);
    setChapterProgress(progress?.chapterProgress || 0);
    setReadingMode(progress?.readingMode || "scroll");
    setSegmentIndex(progress?.segmentIndex || 0);
    setPlaybackSpeed(progress?.speed || 1);
    setChapter(selected); setDrawerOpen(false); setRestoreRequest(x => x + 1);
  }, []);

  useEffect(() => {
    if (!chapter) { setSegments([]); return; }
    if (DEMO_MODE) {
      let segmentIndex = 0;
      setSegments(paragraphs.flatMap((paragraph, paragraphIndex) => {
        const chars = Array.from(paragraph); const result = []; let start = 0;
        for (let cursor = 0; cursor < chars.length; cursor++) {
          if (!"。！？!?；;".includes(chars[cursor]) && !(chars[cursor] === "…" && chars[cursor - 1] === "…")) continue;
          const text = chars.slice(start, cursor + 1).join("");
          result.push({index: segmentIndex++, text, startParagraph: paragraphIndex, endParagraph: paragraphIndex, startChar: start, endChar: cursor + 1, cacheKey: `demo-${paragraphIndex}-${start}`, cached: true}); start = cursor + 1;
        }
        if (start < chars.length) result.push({index: segmentIndex++, text: chars.slice(start).join(""), startParagraph: paragraphIndex, endParagraph: paragraphIndex, startChar: start, endChar: chars.length, cacheKey: `demo-${paragraphIndex}-${start}`, cached: true});
        return result;
      })); return;
    }
    const instruction = chapter.narrationInstruction || `${PRESETS[settings.narrationPreset] || PRESETS.natural} ${settings.customInstruction}`.trim();
    backend.segments(chapter.id, settings.voice, instruction).then(setSegments).catch(e => setStatus(String(e)));
  }, [chapter, paragraphs, settings.voice, settings.narrationPreset, settings.customInstruction]);

  const makePlaybackState = useCallback((overrides: Partial<PlaybackState> = {}): PlaybackState | null => {
    if (!book || !chapter) return null;
    return {
      bookId: book.id, chapterId: chapter.id, paragraphIndex: readingParagraph,
      chapterProgress, readingMode, segmentIndex, segmentTime: 0, speed: playbackSpeed, ...overrides
    };
  }, [book, chapter, readingParagraph, chapterProgress, readingMode, segmentIndex, playbackSpeed]);

  const saveReadingState = useCallback((overrides: Partial<PlaybackState> = {}) => {
    const state = makePlaybackState(overrides);
    if (state) backend.saveProgress(state).then(() => {
      if (syncTimer.current) clearTimeout(syncTimer.current);
      syncTimer.current = window.setTimeout(() => backend.syncProgressNow().catch(() => undefined), 2000);
    }).catch(() => {});
  }, [makePlaybackState]);

  const updateVisibleParagraph = useCallback(() => {
    if (restoringRef.current || Date.now() < suppressReadingEventsUntilRef.current || !chapter) return;
    const root = readingMode === "page" ? copyRef.current : readerRef.current;
    if (!root) return;
    const rootRect = root.getBoundingClientRect();
    const nodes = Array.from(root.querySelectorAll<HTMLElement>("[data-paragraph]"));
    if (!nodes.length) return;
    let best = nodes[0], bestDistance = Number.POSITIVE_INFINITY;
    for (const node of nodes) {
      const rect = node.getBoundingClientRect();
      const distance = readingMode === "page"
        ? Math.abs(rect.left - rootRect.left - 12) + Math.abs(rect.top - rootRect.top) * .05
        : Math.abs(rect.top - rootRect.top - 108);
      const visible = readingMode === "page"
        ? rect.right > rootRect.left + 8 && rect.left < rootRect.right - 8
        : rect.bottom > rootRect.top + 90 && rect.top < rootRect.bottom;
      if (visible && distance < bestDistance) { best = node; bestDistance = distance; }
    }
    const index = Number(best.dataset.paragraph || 0);
    const progress = paragraphs.length ? Math.min(1, (index + .15) / paragraphs.length) : 0;
    setReadingParagraph(index); setChapterProgress(progress);
    if (saveTimer.current) clearTimeout(saveTimer.current);
    saveTimer.current = window.setTimeout(() => saveReadingState({ paragraphIndex: index, chapterProgress: progress }), 220);
  }, [chapter, readingMode, paragraphs.length, saveReadingState]);

  const importBook = async () => {
    setBusy(true);
    const created = await performBookImport(async () => {
      const platform = DEMO_MODE ? "other" : await backend.platformName();
      return platform === "android"
        ? backend.pickAndroidBook()
        : open({ multiple: false, filters: [{ name: "小说", extensions: ["txt", "epub"] }] });
    }, backend.importBook, setStatus);
    try {
      if (created) { await refreshBooks(); await selectBook(created); setStatus("已加入书架"); }
    } catch (error) { setStatus(`导入失败：${error}`); }
    finally { setBusy(false); }
  };

  const reparseCurrentBook = async () => {
    if (!book) return; setBusy(true); setStatus("正在重新解析正文与注释…");
    try { await backend.reparseBook(book.id); const items = await backend.chapters(book.id); setChapters(items); const current = items.find(x => x.position === chapter?.position) || items[0]; setChapter(current); setRestoreRequest(x => x + 1); setStatus("正文与注释已更新"); }
    catch (e) { setStatus(`重新解析失败：${e}`); } finally { setBusy(false); }
  };

  const stopPlayback = useCallback(() => {
    playRun.current += 1; player.pause(); player.clear(); setPlaying(false); setHasQueuedAudio(false); setBusy(false);
  }, []);

  const chooseChapter = useCallback((next: Chapter, paragraph = 0) => {
    const paragraphCount = next.content.split(/\n{2,}/).map(x => x.trim()).filter(Boolean).length;
    const progress = paragraphCount ? Math.min(1, (paragraph + .15) / paragraphCount) : 0;
    pendingParagraphRef.current = paragraph; restoringRef.current = true; suppressReadingEventsUntilRef.current = Date.now() + 700;
    stopPlayback(); setChapter(next); setReadingParagraph(paragraph); setChapterProgress(progress);
    setSegmentIndex(0); setDrawerOpen(false); setRestoreRequest(x => x + 1);
    if (book) backend.saveProgress({ bookId: book.id, chapterId: next.id, paragraphIndex: paragraph,
      chapterProgress: progress, readingMode, segmentIndex: 0, segmentTime: 0, speed: playbackSpeed }).catch(() => {});
  }, [book, readingMode, playbackSpeed, stopPlayback]);

  const changeReadingMode = (mode: ReadingMode) => {
    if (mode === readingMode) return;
    pendingParagraphRef.current = readingParagraph; restoringRef.current = true; suppressReadingEventsUntilRef.current = Date.now() + 700;
    if (mode === "page" && readerRef.current) readerRef.current.scrollTop = 0;
    setReadingMode(mode); saveReadingState({ readingMode: mode }); setRestoreRequest(x => x + 1);
    setStatus(mode === "page" ? "已切换为翻页阅读" : "已切换为滚动阅读");
  };

  const turnPage = (direction: -1 | 1) => {
    if (!copyRef.current) return;
    const gap = Number.parseFloat(getComputedStyle(copyRef.current).columnGap) || 0;
    copyRef.current.scrollBy({ left: direction * (copyRef.current.clientWidth + gap), behavior: "smooth" });
  };

  const enterNarration = () => {
    const targetParagraph = readingParagraph;
    const nearest = segments.findIndex(s => readingParagraph >= s.startParagraph && readingParagraph <= s.endParagraph);
    pendingParagraphRef.current = readingParagraph; restoringRef.current = true; suppressReadingEventsUntilRef.current = Date.now() + 900;
    setSegmentIndex(nearest >= 0 ? nearest : 0); setNarrationMode(true);
    setRestoreRequest(x => x + 1); setStatus("朗读模式 · 点击播放开始");
    window.setTimeout(() => { setReadingParagraph(targetParagraph); scrollToParagraph(targetParagraph, false, 600); }, 0);
  };

  const exitNarration = () => { const targetParagraph=readingParagraph; pendingParagraphRef.current=targetParagraph;restoringRef.current=true;suppressReadingEventsUntilRef.current=Date.now()+900;stopPlayback();setNarrationMode(false);setRestoreRequest(x=>x+1);setStatus("阅读模式");window.setTimeout(()=>{setReadingParagraph(targetParagraph);scrollToParagraph(targetParagraph,false,600);},0); };

  const startAt = useCallback(async (start: number) => {
    if (!chapter || !segments.length || !book) return;
    if (!hasKey) { setSettingsOpen(true); setStatus("请先在设置中填写 MiMo API Key"); return; }
    if (!settings.consented) {
      const allowed = window.confirm("朗读时，当前文本片段会发送至 Xiaomi MiMo 生成语音。书籍、进度和音频缓存仍只保存在本机。是否继续？");
      if (!allowed) return;
      const next = { ...settings, consented: true }; setSettings(next); await backend.saveSettings(next);
    }
    stopPlayback(); const run = ++playRun.current; player.setSpeed(playbackSpeed); await player.play();
    setPlaying(true); setHasQueuedAudio(true); setBusy(true);
    const instruction = chapter.narrationInstruction || `${PRESETS[settings.narrationPreset] || PRESETS.natural} ${settings.customInstruction}`.trim();
    for (let i = Math.max(0, start); i < segments.length && playRun.current === run; i++) {
      const current = segments[i];
      player.markSegment(i);
      if (i === Math.max(0, start)) setStatus(current.cached ? "正在载入本地朗读" : "MiMo 正在准备朗读");
      try {
        await backend.speak(current.text, current.cacheKey, settings.voice, instruction, event => {
          if (playRun.current !== run) return;
          if (event.kind === "audio" && event.data) player.pushBase64(event.data);
          if (event.kind === "error") setStatus(event.message || "语音生成失败");
        });
      } catch (e) { setStatus(`朗读中断：${e}`); setPlaying(false); setHasQueuedAudio(false); setBusy(false); return; }
    }
    if (playRun.current === run) { setBusy(false); player.finish(); setStatus("本章已加入播放队列"); }
  }, [chapter, segments, book, hasKey, settings, stopPlayback, playbackSpeed, paragraphs.length, scrollToParagraph, readingMode]);

  const togglePlay = async () => {
    if (isPlaying) { player.pause(); setPlaying(false); setStatus("已暂停"); }
    else if (hasQueuedAudio) { await player.play(); setPlaying(true); setStatus("继续朗读"); }
    else startAt(segmentIndex);
  };

  const addBookmark = async () => {
    if (!book || !chapter) return;
    const mark = await backend.addBookmark(book.id, chapter.id, readingParagraph, `${chapter.title} · 第 ${readingParagraph + 1} 段`);
    setBookmarks(x => [mark, ...x]); setStatus("书签已夹在当前段落");
  };

  const setSleep = (minutes: number) => {
    if (sleepTimer.current) clearTimeout(sleepTimer.current); setSleepMinutes(minutes);
    if (minutes) sleepTimer.current = window.setTimeout(() => { stopPlayback(); setSleepMinutes(0); setStatus("定时朗读已结束"); }, minutes * 60_000);
  };

  const cycleSpeed = () => {
    const speeds = [.75, 1, 1.25, 1.5, 2]; const next = speeds[(speeds.indexOf(playbackSpeed) + 1) % speeds.length];
    setPlaybackSpeed(next); player.setSpeed(next); saveReadingState({ speed: next }); setStatus(`朗读速度 ${next}×`);
  };

  useEffect(() => {
    const keydown = (event: KeyboardEvent) => {
      if (readingMode !== "page" || settingsOpen || bookmarksOpen) return;
      if (event.key === "ArrowLeft") turnPage(-1); if (event.key === "ArrowRight") turnPage(1);
    };
    window.addEventListener("keydown", keydown); return () => window.removeEventListener("keydown", keydown);
  }, [readingMode, settingsOpen, bookmarksOpen]);

  useEffect(() => () => { playRun.current += 1; if (saveTimer.current) clearTimeout(saveTimer.current); if (syncTimer.current) clearTimeout(syncTimer.current); }, []);

  const filteredBooks = books.filter(b => `${b.title}${b.author || ""}`.toLowerCase().includes(query.toLowerCase()));

  return (
    <div className="app-shell" data-layout={adaptiveLayout}>
      <NavigationRail
        bookmarkCount={bookmarks.length}
        bookmarksOpen={bookmarksOpen}
        onBookmarks={() => setBookmarksOpen(true)}
        onLibrary={() => { if (book) { saveReadingState(); void refreshBooks(); setBook(null); } }}
        onSettings={() => setSettingsOpen(true)}
        onSync={() => setSyncOpen(true)}
      />

      <section className={`books-panel ${book ? "has-reader" : ""}`}>
        <header className="panel-header"><div><p className="eyebrow">LOCAL LIBRARY</p><h1>我的书架</h1></div><button className="icon-button" onClick={importBook} disabled={busy} aria-label="导入小说"><Plus size={20}/></button></header>
        <label className="search"><Search size={17}/><input value={query} onChange={e => setQuery(e.target.value)} placeholder="搜索书名或作者" aria-label="搜索书架"/></label>
        <div className="book-list">
          {filteredBooks.map(item => <button key={item.id} className={`book-row ${book?.id === item.id ? "selected" : ""}`} onClick={() => selectBook(item)}>
            <BookCover book={item}/><span className="book-meta"><strong>{item.title}</strong><small>{item.author || `${item.chapterCount} 章`} · {Math.round(item.progress * 100)}%</small><i><span style={{width:`${Math.round(item.progress * 100)}%`}}/></i></span>
          </button>)}
          {!books.length && <div className="empty-library"><div className="empty-glyph"><BookOpen/></div><h2>书架还很安静</h2><p>导入 TXT 或 EPUB，让第一段声音落在书页上。</p><button className="primary-button" onClick={importBook}><Download size={17}/> 导入一本书</button></div>}
        </div>
      </section>

      {book && chapter ? <main className={`reader-shell ${narrationMode ? "narration-open" : ""}`}>
        <aside className={`chapter-panel ${drawerOpen ? "open" : ""}`}>
          <div className="chapter-head"><button className="mobile-close" onClick={() => setDrawerOpen(false)} aria-label="关闭目录"><X/></button><p>目录</p><span>{chapters.length} 章</span><button className="reparse-button" onClick={reparseCurrentBook} disabled={busy} aria-label="重新解析正文和注释" title="重新解析正文和注释"><RefreshCw size={14}/></button></div>
          <div className="chapter-list">{chapters.map((item, idx) => <div key={item.id} className={`chapter-row ${chapter.id === item.id ? "active" : ""}`}>
            <button onClick={() => chooseChapter(item)}><span>{String(idx + 1).padStart(2,"0")}</span><strong>{item.title}</strong></button>
            <button className="chapter-more" aria-label={`编辑${item.title}`} onClick={() => editChapter(item, chapters, async () => { const list = await backend.chapters(book.id); setChapters(list); setChapter(list.find(c => c.id === item.id) || list[0]); })}><MoreHorizontal size={16}/></button>
          </div>)}</div>
        </aside>

        <article ref={readerRef} data-reading-paragraph={readingParagraph} data-segment-index={segmentIndex} onScroll={readingMode === "scroll" ? updateVisibleParagraph : undefined} className={`reader mode-${readingMode}`} style={{"--page-width": `${settings.pageWidth}px`, "--reader-size": `${settings.fontSize}px`, "--reader-leading": settings.lineHeight} as React.CSSProperties}>
          <header className="reader-toolbar">
            <div className="toolbar-left"><button className="icon-button menu-button" onClick={() => setDrawerOpen(true)} aria-label="打开目录"><Menu size={19}/></button><button className="text-button" onClick={() => { saveReadingState(); refreshBooks(); setBook(null); }}><ChevronLeft size={17}/> 返回书架</button></div>
            <div className="reading-data"><strong>{wholeBookPercent.toFixed(1)}%</strong><span>全书进度</span></div>
            <div className="reader-actions">
              <div className="mode-switch" aria-label="阅读方式"><button className={readingMode === "scroll" ? "active" : ""} onClick={() => changeReadingMode("scroll")} aria-label="滚动阅读"><Rows3 size={17}/></button><button className={readingMode === "page" ? "active" : ""} onClick={() => changeReadingMode("page")} aria-label="翻页阅读"><BookOpenText size={17}/></button></div>
              <button className="icon-button" onClick={addBookmark} aria-label="添加书签"><BookmarkIcon size={18}/></button>
              {!narrationMode ? <button className="narration-button" onClick={enterNarration}><Headphones size={17}/> 朗读</button> : <button className="text-button exit-narration" onClick={exitNarration}><X size={16}/> 退出朗读</button>}
              <button className="icon-button" onClick={() => setSettingsOpen(true)} aria-label="阅读设置"><SettingsIcon size={18}/></button>
            </div>
          </header>
          <div className="page">
            {narrationMode && <div className="voice-bookmark" aria-label={`朗读进度 ${wholeBookPercent.toFixed(1)}%`}><span style={{height:`${chapterProgress * 100}%`}}/><i/></div>}
            <div ref={copyRef} onScroll={readingMode === "page" ? updateVisibleParagraph : undefined} className="chapter-copy">
              {paragraphs.map((paragraph, index) => {
                const activeText = narrationMode && activeSegment?.startParagraph === index ? activeSegment.text : "";
                const chars = Array.from(paragraph); const start = activeText ? activeSegment.startChar : -1; const end = activeText ? activeSegment.endChar : -1;
                return <p data-paragraph={index} key={index} className={paragraph.startsWith("【注释】") ? "annotation" : ""}>{start >= 0 ? <>{chars.slice(0,start).join("")}<mark className="speaking-inline">{chars.slice(start,end).join("")}</mark>{chars.slice(end).join("")}</> : paragraph}</p>;
              })}
            </div>
            {readingMode === "page" && <><button className="page-turn previous" onClick={() => turnPage(-1)} aria-label="上一页"><ChevronLeft/></button><button className="page-turn next" onClick={() => turnPage(1)} aria-label="下一页"><ChevronRight/></button></>}
          </div>
        </article>

        {narrationMode && <footer className="player-bar">
          <div className="now-playing"><Volume2 size={18}/><span><small>{status}</small><strong>{chapter.title} · 第 {activeSegment?.startParagraph != null ? activeSegment.startParagraph + 1 : readingParagraph + 1} 段</strong></span></div>
          <div className="transport"><button onClick={() => startAt(Math.max(0, segmentIndex - 1))} aria-label="上一段"><SkipBack/></button><button className="play-button" onClick={togglePlay} aria-label={isPlaying ? "暂停" : "播放"}>{isPlaying ? <Pause/> : <Play fill="currentColor"/>}</button><button onClick={() => startAt(Math.min(segments.length - 1, segmentIndex + 1))} aria-label="下一段"><SkipForward/></button></div>
          <div className="player-tools"><button className="speed-button" onClick={cycleSpeed} aria-label="切换朗读速度">{playbackSpeed}×</button><label className="sleep-select"><Clock3 size={16}/><select value={sleepMinutes} onChange={e => setSleep(Number(e.target.value))} aria-label="定时关闭"><option value="0">不定时</option><option value="15">15 分钟</option><option value="30">30 分钟</option><option value="60">60 分钟</option></select></label><span className="progress-label">{wholeBookPercent.toFixed(1)}%</span></div>
          <div className="player-progress"><span style={{width:`${wholeBookPercent}%`}}/></div>
        </footer>}
      </main> : books.length > 0 && <main className="welcome-reader"><div className="big-quote">“</div><h2>挑一本书，<br/>让文字开始呼吸。</h2><p>所有书籍与进度只保存在这台电脑上。</p></main>}

      {settingsOpen && <SettingsPanel settings={settings} setSettings={setSettings} hasKey={hasKey} onKeySaved={() => setHasKey(true)} onClose={() => setSettingsOpen(false)}/>} 
      {syncOpen && <SyncCenter onClose={() => setSyncOpen(false)}/>}
      {bookmarksOpen && <div className="modal-backdrop bookmark-backdrop" onMouseDown={e => e.currentTarget === e.target && setBookmarksOpen(false)}><section className="bookmark-sheet" role="dialog" aria-modal="true" aria-labelledby="bookmark-title">
        <header><div><p className="eyebrow">MARGINALIA</p><h2 id="bookmark-title">我的书签</h2></div><button className="icon-button" onClick={() => setBookmarksOpen(false)} aria-label="关闭书签"><X/></button></header>
        <div className="bookmark-list">{bookmarks.map(mark => { const target = chapters.find(c => c.id === mark.chapterId); return <div className="bookmark-item" key={mark.id}><button onClick={() => { if (target) chooseChapter(target, Number(mark.offset)); setBookmarksOpen(false); }}><BookmarkIcon size={16}/><span><strong>{mark.label}</strong><small>{target?.title || "章节"} · {new Date(mark.createdAt).toLocaleDateString()}</small></span></button><button className="icon-button" aria-label={`删除书签${mark.label}`} onClick={async()=>{await backend.removeBookmark(mark.id);setBookmarks(x=>x.filter(m=>m.id!==mark.id));}}><Trash2 size={16}/></button></div>; })}
          {!bookmarks.length && <div className="empty-bookmarks"><BookmarkIcon/><p>{book ? "还没有为这本书添加书签" : "打开一本书后，可以在页顶夹入书签"}</p></div>}
        </div>
      </section></div>}
      {status && <div className="status-toast" role="status">{status}</div>}
      <BottomNavigation
        bookmarksOpen={bookmarksOpen}
        onBookmarks={() => setBookmarksOpen(true)}
        onLibrary={() => { if (book) { saveReadingState(); void refreshBooks(); setBook(null); } }}
        onSettings={() => setSettingsOpen(true)}
        onSync={() => setSyncOpen(true)}
      />
    </div>
  );
}

function BookCover({ book }: { book: Book }) {
  if (book.coverData) return <img className="book-cover" src={book.coverData} alt={`${book.title}封面`}/>;
  const glyph = book.title.replace(/[《》\s]/g, "").slice(0, 2);
  return <span className="book-cover generated"><i>{glyph}</i><b>{book.format.toUpperCase()}</b></span>;
}

async function editChapter(item: Chapter, chapters: Chapter[], refresh: () => Promise<void>) {
  const action = window.prompt(`编辑「${item.title}」\n输入：rename 新标题 / split 段落序号 / merge / style 朗读指令 / style clear`, `rename ${item.title}`);
  if (!action) return;
  if (action.startsWith("rename ")) await backend.renameChapter(item.id, action.slice(7).trim());
  else if (action.startsWith("split ")) await backend.splitChapter(item.id, Math.max(1, Number(action.slice(6))) - 1, `${item.title}（续）`);
  else if (action === "merge" && chapters.at(-1)?.id !== item.id) await backend.mergeChapter(item.id);
  else if (action === "style clear") await backend.setChapterInstruction(item.id, null);
  else if (action.startsWith("style ")) await backend.setChapterInstruction(item.id, action.slice(6).trim());
  await refresh();
}

function SettingsPanel({ settings, setSettings, hasKey, onKeySaved, onClose }: { settings: AppSettings; setSettings: (s: AppSettings) => void; hasKey: boolean; onKeySaved: () => void; onClose: () => void }) {
  const [draft, setDraft] = useState(settings); const [apiKey, setApiKey] = useState("");
  const [message, setMessage] = useState(hasKey ? "已安全保存在系统凭据库" : "尚未设置"); const [cache, setCache] = useState({bytes:0,files:0});
  useEffect(() => { backend.cacheStats().then(setCache).catch(() => {}); }, []);
  const save = async () => { await backend.saveSettings(draft); setSettings(draft); document.documentElement.dataset.theme = draft.theme; onClose(); };
  const saveKey = async () => { setMessage("正在验证…"); try { await backend.validateApiKey(apiKey); await backend.saveApiKey(apiKey); setApiKey(""); setMessage("验证成功，已存入系统凭据库"); onKeySaved(); } catch(e) { setMessage(`验证失败：${e}`); } };
  return <div className="modal-backdrop" onMouseDown={e => e.currentTarget === e.target && onClose()}><section className="settings-panel" role="dialog" aria-modal="true" aria-labelledby="settings-title">
    <header><div><p className="eyebrow">PREFERENCES</p><h2 id="settings-title">阅读与声音</h2></div><button className="icon-button" onClick={onClose} aria-label="关闭设置"><X/></button></header>
    <div className="settings-scroll">
      <fieldset><legend>MiMo API</legend><label>API Key<input type="password" value={apiKey} onChange={e => setApiKey(e.target.value)} placeholder={hasKey ? "输入新 Key 以替换" : "粘贴 Xiaomi MiMo API Key"}/></label><div className="field-row"><small>{message}</small><button className="secondary-button" disabled={!apiKey} onClick={saveKey}>验证并保存</button></div></fieldset>
      <fieldset><legend>朗读声音</legend><div className="two-columns"><label>音色<select value={draft.voice} onChange={e => setDraft({...draft,voice:e.target.value as Voice})}>{VOICES.map(v => <option key={v}>{v}</option>)}</select></label><label>风格<select value={draft.narrationPreset} onChange={e => setDraft({...draft,narrationPreset:e.target.value})}><option value="natural">自然旁白</option><option value="gentle">温柔</option><option value="suspense">悬疑</option><option value="heroic">热血</option></select></label></div><label>补充指令<textarea value={draft.customInstruction} onChange={e => setDraft({...draft,customInstruction:e.target.value})} placeholder="例如：像深夜电台一样，语速稍慢。"/></label></fieldset>
      <fieldset><legend>书页</legend><div className="range-field"><span>字号</span><input type="range" min="16" max="28" value={draft.fontSize} onChange={e => setDraft({...draft,fontSize:Number(e.target.value)})}/><b>{draft.fontSize}px</b></div><div className="range-field"><span>行距</span><input type="range" min="1.5" max="2.4" step=".1" value={draft.lineHeight} onChange={e => setDraft({...draft,lineHeight:Number(e.target.value)})}/><b>{draft.lineHeight}</b></div><div className="range-field"><span>页宽</span><input type="range" min="560" max="920" step="20" value={draft.pageWidth} onChange={e => setDraft({...draft,pageWidth:Number(e.target.value)})}/><b>{draft.pageWidth}px</b></div><div className="theme-toggle"><button className={draft.theme === "light" ? "active" : ""} onClick={() => setDraft({...draft,theme:"light"})}><Sun/> 浅色</button><button className={draft.theme === "dark" ? "active" : ""} onClick={() => setDraft({...draft,theme:"dark"})}><Moon/> 夜间</button></div></fieldset>
      <fieldset><legend>音频缓存</legend><div className="cache-summary"><span><strong>{(cache.bytes/1024/1024).toFixed(1)} MB</strong><small>{cache.files} 个片段 · 上限 {draft.cacheLimitMb} MB</small></span><button className="danger-button" onClick={async()=>{await backend.clearCache();setCache({bytes:0,files:0});}}><Trash2/> 清空</button></div></fieldset>
    </div><footer><button className="text-button" onClick={onClose}>取消</button><button className="primary-button" onClick={save}>保存设置</button></footer>
  </section></div>;
}

export default App;
