# Android Shared Foundation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn the current Windows-first monolith into a tested cross-platform core with stable book/chapter fingerprints and focused frontend modules, without changing user-visible behavior.

**Architecture:** Rust parsing, storage, TTS, and platform services move behind focused modules while Tauri commands remain a thin adapter. React orchestration is split by feature, and platform-dependent operations are accessed through explicit interfaces.

**Tech Stack:** Tauri 2.11, Rust 2021, rusqlite, React 19, TypeScript 5.9, Vitest 4

---

### Task 1: Establish a reproducible baseline

**Files:**
- Modify: `.gitignore`
- Verify: `package.json`
- Verify: `src-tauri/Cargo.toml`

- [ ] **Step 1: Record baseline verification**

Run:

```powershell
npm test
npm run build
Push-Location src-tauri; cargo test --lib; Pop-Location
```

Expected: all existing tests pass and the production frontend builds. Save failures in `docs/superpowers/plans/baseline-results.md` before changing code.

- [ ] **Step 2: Ignore generated and local-only artifacts**

Append exactly:

```gitignore
.superpowers/
.worktrees/
*.MP3
*.mp3
*.WAV
*.wav
```

- [ ] **Step 3: Initialize version control and commit the baseline**

Run:

```powershell
git init
git add .gitignore package.json package-lock.json tsconfig.json vite.config.ts index.html assets public src src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/build.rs src-tauri/capabilities src-tauri/icons src-tauri/src src-tauri/tauri.conf.json README.md docs
git commit -m "chore: establish mimo reader baseline"
```

Expected: `git status --short` is empty except for intentionally ignored local artifacts.

Immediately after the baseline commit, create branch `feature/android-app` in an ignored `.worktrees/android-app` worktree and execute all remaining tasks there.

### Task 2: Add stable book and chapter fingerprints test-first

**Files:**
- Create: `src-tauri/src/fingerprint.rs`
- Modify: `src-tauri/src/storage.rs`
- Modify: `src-tauri/src/models.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src/types.ts`

- [ ] **Step 1: Write failing fingerprint tests**

Create `src-tauri/src/fingerprint.rs` with the tests first:

```rust
use sha2::{Digest, Sha256};

pub fn book_fingerprint(_bytes: &[u8]) -> String { String::new() }
pub fn chapter_fingerprint(_position: i64, _title: &str, _content: &str) -> String { String::new() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn book_fingerprint_is_stable_and_content_sensitive() {
        assert_eq!(book_fingerprint(b"same"), book_fingerprint(b"same"));
        assert_ne!(book_fingerprint(b"same"), book_fingerprint(b"different"));
        assert_eq!(book_fingerprint(b"same").len(), 64);
    }

    #[test]
    fn chapter_fingerprint_normalizes_line_endings_but_keeps_position() {
        assert_eq!(
            chapter_fingerprint(0, " 第一章 ", "甲\r\n\r\n乙"),
            chapter_fingerprint(0, "第一章", "甲\n\n乙")
        );
        assert_ne!(
            chapter_fingerprint(0, "第一章", "甲\n\n乙"),
            chapter_fingerprint(1, "第一章", "甲\n\n乙")
        );
    }
}
```

- [ ] **Step 2: Run the tests and verify failure**

Run: `cargo test --manifest-path src-tauri/Cargo.toml fingerprint`

Expected: FAIL because both functions return an empty string.

- [ ] **Step 3: Implement canonical SHA-256 fingerprints**

Replace the stubs with:

```rust
fn sha256_hex(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
        hash.update([0]);
    }
    hex::encode(hash.finalize())
}

pub fn book_fingerprint(bytes: &[u8]) -> String {
    sha256_hex(&[bytes])
}

pub fn chapter_fingerprint(position: i64, title: &str, content: &str) -> String {
    let position = position.to_string();
    let title = title.trim();
    let content = content.replace("\r\n", "\n").replace('\r', "\n");
    sha256_hex(&[position.as_bytes(), title.as_bytes(), content.trim().as_bytes()])
}
```

- [ ] **Step 4: Migrate storage idempotently**

Add nullable columns so existing rows remain readable:

```rust
let _ = conn.execute("ALTER TABLE books ADD COLUMN fingerprint TEXT", []);
let _ = conn.execute("ALTER TABLE chapters ADD COLUMN fingerprint TEXT", []);
conn.execute("CREATE UNIQUE INDEX IF NOT EXISTS idx_books_fingerprint ON books(fingerprint) WHERE fingerprint IS NOT NULL", [])?;
conn.execute("CREATE INDEX IF NOT EXISTS idx_chapters_fingerprint ON chapters(book_id, fingerprint)", [])?;
```

During import, calculate `book_fingerprint(&bytes)` and each `chapter_fingerprint(position, title, content)` in the same transaction as the insert. During migration, lazily backfill a book fingerprint from its private library copy when first loaded.

- [ ] **Step 5: Expose fingerprints in shared models**

Add these fields to Rust and TypeScript models:

```rust
pub struct Book {
    pub id: i64,
    pub title: String,
    pub author: Option<String>,
    pub cover_data: Option<String>,
    pub format: String,
    pub chapter_count: i64,
    pub progress: f64,
    pub updated_at: String,
    pub fingerprint: Option<String>,
}

pub struct Chapter {
    pub id: i64,
    pub book_id: i64,
    pub title: String,
    pub position: i64,
    pub content: String,
    pub narration_instruction: Option<String>,
    pub fingerprint: Option<String>,
}
```

```ts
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
```

- [ ] **Step 6: Run migration and behavior tests**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml
npm run build
```

Expected: PASS, including two consecutive `init_db` calls and import of the same fixture producing the same fingerprint.

- [ ] **Step 7: Commit**

```powershell
git add src-tauri/src src/types.ts
git commit -m "feat: add stable book and chapter fingerprints"
```

### Task 3: Split Rust into deep modules without changing commands

**Files:**
- Create: `src-tauri/src/models.rs`
- Create: `src-tauri/src/storage.rs`
- Create: `src-tauri/src/parser/mod.rs`
- Create: `src-tauri/src/parser/txt.rs`
- Create: `src-tauri/src/parser/epub.rs`
- Create: `src-tauri/src/tts.rs`
- Create: `src-tauri/src/commands.rs`
- Modify: `src-tauri/src/lib.rs`

- [ ] **Step 1: Move existing tests next to their owners**

Move parsing tests to `parser`, fingerprint/migration tests to `storage`, and segmentation/WAV tests to `tts`. Do not rewrite assertions during the move.

- [ ] **Step 2: Run tests after test-only movement**

Run: `cargo test --manifest-path src-tauri/Cargo.toml`

Expected: PASS with the same test count as before the move plus Task 2 tests.

- [ ] **Step 3: Introduce module interfaces**

Use these public boundaries:

```rust
// parser/mod.rs
pub struct ParsedBook {
    pub title: String,
    pub author: Option<String>,
    pub cover_data: Option<String>,
    pub chapters: Vec<(String, String)>,
}
pub fn parse_book(path: &std::path::Path, bytes: &[u8]) -> crate::AppResult<ParsedBook>;

// storage.rs
pub struct Repository { pub(crate) conn: std::sync::Mutex<rusqlite::Connection> }
impl Repository {
    pub fn open(path: &std::path::Path) -> crate::AppResult<Self>;
    pub fn import_parsed_book(&self, source: &std::path::Path, bytes: &[u8], parsed: ParsedBook) -> crate::AppResult<Book>;
}

// tts.rs
pub fn segment_text(text: &str, voice: &str, instruction: &str, cache_dir: &std::path::Path) -> Vec<TtsSegment>;
pub fn wrap_wav(pcm: &[u8]) -> Vec<u8>;
```

- [ ] **Step 4: Make Tauri commands thin adapters**

`commands.rs` may read `State<AppState>` and `Channel<AudioEvent>`, but parsing, SQL, key calculation, and HTTP response parsing must live in their owning modules. `lib.rs` must only declare modules, build `AppState`, register plugins, and call `generate_handler!`.

- [ ] **Step 5: Verify no behavior regression**

Run:

```powershell
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo test --manifest-path src-tauri/Cargo.toml
npm run build
```

Expected: PASS.

- [ ] **Step 6: Commit**

```powershell
git add src-tauri/src
git commit -m "refactor: split rust backend into focused modules"
```

### Task 4: Add frontend platform and feature boundaries

**Files:**
- Create: `src/platform/types.ts`
- Create: `src/platform/tauri.ts`
- Create: `src/features/library/LibraryPanel.tsx`
- Create: `src/features/reader/ReaderView.tsx`
- Create: `src/features/player/PlayerBar.tsx`
- Create: `src/features/bookmarks/BookmarksSheet.tsx`
- Create: `src/features/settings/SettingsPanel.tsx`
- Create: `src/features/reader/reading-position.ts`
- Create: `src/features/reader/reading-position.test.ts`
- Modify: `src/App.tsx`
- Modify: `src/styles.css`

- [ ] **Step 1: Characterize reading position calculations**

Create the failing test:

```ts
import { describe, expect, it } from "vitest";
import { chapterProgress, wholeBookPercent } from "./reading-position";

describe("reading position", () => {
  it("maps a paragraph and character offset to chapter progress", () => {
    expect(chapterProgress(1, 5, 10, 20)).toBeCloseTo(0.15);
  });

  it("maps chapter progress to bounded whole-book percent", () => {
    expect(wholeBookPercent(2, 0.5, 10)).toBe(25);
    expect(wholeBookPercent(9, 2, 10)).toBe(100);
  });
});
```

- [ ] **Step 2: Verify the test fails**

Run: `npm test -- src/features/reader/reading-position.test.ts`

Expected: FAIL because the module does not exist.

- [ ] **Step 3: Implement the pure calculations**

```ts
export function chapterProgress(paragraph: number, char: number, paragraphs: number, paragraphChars: number) {
  if (paragraphs <= 0) return 0;
  const within = paragraphChars > 0 ? char / paragraphChars : 0;
  return Math.min(1, Math.max(0, (paragraph + within) / paragraphs));
}

export function wholeBookPercent(position: number, progress: number, chapters: number) {
  if (chapters <= 0) return 0;
  return Math.min(100, Math.max(0, ((position + progress) / chapters) * 100));
}
```

- [ ] **Step 4: Define the platform API**

```ts
export interface PlatformApi {
  readonly kind: "windows" | "android" | "web";
  pickBook(): Promise<string | null>;
  onForeground(callback: () => void): () => void;
}
```

`src/platform/tauri.ts` implements `pickBook` using `@tauri-apps/plugin-dialog` and returns a no-op foreground unsubscribe until the Android plan replaces it.

- [ ] **Step 5: Extract presentational components**

Move JSX and local presentation callbacks into the listed feature files. Keep book selection, playback queue ownership, progress persistence, and settings ownership in `App.tsx` for this task. Use these exported prop boundaries; components must not call `invoke` directly:

```ts
export type LibraryPanelProps = {
  books: Book[]; selectedBookId: number | null; query: string; busy: boolean;
  onQueryChange(value: string): void; onImport(): void; onSelect(book: Book): void;
};
export type ReaderViewProps = {
  book: Book; chapter: Chapter; chapters: Chapter[]; settings: AppSettings;
  readingMode: "scroll" | "page"; readingParagraph: number; chapterProgress: number;
  narrationMode: boolean; activeSegment: Segment | undefined;
  onBack(): void; onOpenDirectory(): void; onAddBookmark(): void;
  onChangeMode(mode: "scroll" | "page"): void; onToggleNarration(): void;
};
export type PlayerBarProps = {
  playing: boolean; speed: number; sleepMinutes: number; progressPercent: number;
  status: string; onPrevious(): void; onToggle(): void; onNext(): void;
  onCycleSpeed(): void; onSleepChange(minutes: number): void;
};
```

- [ ] **Step 6: Run tests and production build**

Run:

```powershell
npm test
npm run build
```

Expected: PASS. In `npm run dev -- --host`, `?reader-test` renders the same desktop layout at 1440×900 and existing narrow layout at 390×844.

- [ ] **Step 7: Commit**

```powershell
git add src
git commit -m "refactor: split frontend into feature modules"
```

### Task 5: Foundation completion gate

**Files:**
- Modify: `docs/DEVELOPMENT_GUIDE.md`
- Create: `docs/verification/android-foundation.md`

- [ ] **Step 1: Document the new module map and fingerprint rules**

Document each module's responsibility, public entry point, and the rule that changing chapter canonicalization requires a fingerprint version bump.

- [ ] **Step 2: Run the complete gate**

```powershell
npm test
npm run build
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
cargo test --manifest-path src-tauri/Cargo.toml
git status --short
```

Expected: all commands pass; only the verification document is uncommitted.

- [ ] **Step 3: Record results and commit**

Write command, timestamp, exit code, and test count to `docs/verification/android-foundation.md`, then run:

```powershell
git add docs
git commit -m "docs: record android foundation verification"
```
