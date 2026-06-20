import { invoke, Channel } from "@tauri-apps/api/core";
import type { AppSettings, Book, Bookmark, Chapter, PlaybackState, Segment } from "../types";

export const backend = {
  listBooks: () => invoke<Book[]>("list_books"),
  platformName: () => invoke<"android" | "windows" | "other">("platform_name"),
  pickAndroidBook: () => invoke<string | null>("pick_android_book"),
  startSyncHost: () => invoke<HostStatus>("start_sync_host"),
  stopSyncHost: () => invoke<HostStatus>("stop_sync_host"),
  syncHostStatus: () => invoke<HostStatus>("sync_host_status"),
  createSyncPairingCode: () => invoke<{code:string;expiresAt:string}>("create_sync_pairing_code"),
  pairSyncHost: (address: string, code: string) => invoke<void>("pair_sync_host", { address, code }),
  syncProgressNow: () => invoke<SyncResult>("sync_progress_now"),
  discoverSyncHosts: () => invoke<DiscoveredHost[]>("discover_sync_hosts"),
  listSyncConflicts: () => invoke<SyncConflict[]>("list_sync_conflicts"),
  resolveSyncConflict: (conflictId: string, choice: "host" | "client") => invoke<void>("resolve_sync_conflict", { conflictId, choice }),
  listSyncDevices: () => invoke<PairedDevice[]>("list_sync_devices"),
  revokeSyncDevice: (deviceId: string) => invoke<void>("revoke_sync_device", { deviceId }),
  importBook: (path: string) => invoke<Book>("import_book", { path }),
  reparseBook: (bookId: number) => invoke<void>("reparse_book", { bookId }),
  deleteBook: (bookId: number) => invoke<void>("delete_book", { bookId }),
  chapters: (bookId: number) => invoke<Chapter[]>("get_chapters", { bookId }),
  renameChapter: (chapterId: number, title: string) => invoke<void>("rename_chapter", { chapterId, title }),
  setChapterInstruction: (chapterId: number, instruction: string | null) => invoke<void>("set_chapter_instruction", { chapterId, instruction }),
  mergeChapter: (chapterId: number) => invoke<void>("merge_chapter_with_next", { chapterId }),
  splitChapter: (chapterId: number, paragraphIndex: number, title: string) => invoke<void>("split_chapter", { chapterId, paragraphIndex, title }),
  segments: (chapterId: number, voice: string, instruction: string) => invoke<Segment[]>("segment_chapter", { chapterId, voice, instruction }),
  bookmarks: (bookId: number) => invoke<Bookmark[]>("list_bookmarks", { bookId }),
  addBookmark: (bookId: number, chapterId: number, offset: number, label: string) => invoke<Bookmark>("add_bookmark", { bookId, chapterId, offset, label }),
  removeBookmark: (bookmarkId: number) => invoke<void>("remove_bookmark", { bookmarkId }),
  saveProgress: (state: PlaybackState) => invoke<void>("save_playback_state", { playback: state }),
  loadProgress: (bookId: number) => invoke<PlaybackState | null>("load_playback_state", { bookId }),
  getSettings: () => invoke<Partial<AppSettings>>("get_settings"),
  saveSettings: (settings: AppSettings) => invoke<void>("save_settings", { settings }),
  hasApiKey: () => invoke<boolean>("has_api_key"),
  saveApiKey: (apiKey: string) => invoke<void>("save_api_key", { apiKey }),
  validateApiKey: (apiKey?: string) => invoke<void>("validate_api_key", { apiKey: apiKey || null }),
  cacheStats: () => invoke<{ bytes: number; files: number }>("cache_stats"),
  clearCache: () => invoke<void>("clear_cache"),
  speak: async (text: string, cacheKey: string, voice: string, instruction: string, onEvent: (event: AudioEvent) => void) => {
    const channel = new Channel<AudioEvent>();
    channel.onmessage = onEvent;
    return invoke<void>("synthesize_segment", { text, cacheKey, voice, instruction, channel });
  }
};

export type AudioEvent = { kind: "start" | "audio" | "done" | "error"; data?: string; cached?: boolean; message?: string };
export type HostStatus = { enabled: boolean; port: number | null; hostId: string; address: string | null };
export type SyncResult = { sent: number; applied: number; conflicts: number; skipped: number; syncedAt: string };
export type DiscoveredHost = { hostId: string; name: string; address: string; protocolVersion: number };
export type SyncProgress = { bookFingerprint:string;chapterFingerprint:string;paragraphIndex:number;chapterProgress:number;readingMode:string;segmentIndex:number;segmentTime:number;speed:number;baseRevision:number;mutationId:string;updatedAt:string };
export type SyncConflict = { id:string;bookFingerprint:string;host:SyncProgress|null;client:SyncProgress;createdAt:string };
export type PairedDevice = { deviceId:string;displayName:string;pairedAt:string;lastSeenAt:string|null;revokedAt:string|null };
