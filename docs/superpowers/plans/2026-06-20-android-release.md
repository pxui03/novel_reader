# Android Release Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Prove Windows/Android feature parity, produce reproducible signed release artifacts, and hand over installation, pairing, sync, and troubleshooting documentation.

**Architecture:** Release work changes no product behavior. It freezes dependency/tool versions, exercises automated and device matrices, configures secret-free signing inputs, and records artifact hashes.

**Tech Stack:** npm, Cargo, Gradle, Android SDK/ADB, PowerShell, Tauri 2

---

### Task 1: Make release builds reproducible

**Files:**
- Modify: `package.json`
- Modify: `src-tauri/tauri.conf.json`
- Modify: Android Gradle configuration
- Create: `scripts/verify-release.ps1`
- Create: `.env.release.example`

- [ ] **Step 1: Add explicit scripts**

Add:

```json
{
  "scripts": {
    "verify": "npm test && npm run build",
    "android:debug": "tauri android build --debug",
    "android:release": "tauri android build --apk --aab",
    "windows:release": "tauri build --no-bundle"
  }
}
```

- [ ] **Step 2: Keep signing secrets outside the repository**

`.env.release.example` names `ANDROID_KEYSTORE_PATH`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, and `ANDROID_KEY_PASSWORD` with empty values. Gradle reads environment variables and fails with a clear message when a release build lacks them. Never add a keystore or real password to Git.

- [ ] **Step 3: Create the verification script**

`scripts/verify-release.ps1` runs frontend tests/build, `cargo fmt --check`, Rust tests, Windows release, Android debug, then prints artifact paths and SHA-256 hashes. Set `$ErrorActionPreference = 'Stop'` so the first failure stops the gate.

- [ ] **Step 4: Run and commit**

Run: `powershell -ExecutionPolicy Bypass -File scripts/verify-release.ps1`

Expected: PASS and hashes for Windows EXE and Android debug APK.

```powershell
git add package.json package-lock.json src-tauri scripts .env.release.example
git commit -m "build: add reproducible windows and android release gates"
```

### Task 2: Complete regression and accessibility testing

**Files:**
- Create: `docs/verification/release-matrix.md`
- Modify: UI files only if a verified defect is found

- [ ] **Step 1: Run Windows regression**

Verify import, reparse, chapter edits, reading modes, bookmarks, settings, TTS stream, cache reuse, sentence highlight, speed, sleep timer, restart restore, sync host, pairing, conflict, and device revoke.

- [ ] **Step 2: Run Android API/device matrix**

Use API 29 phone, current stable API phone, and 10-inch tablet profiles. Verify cold start, permission denial/retry, TXT/EPUB, every reader/player function, background audio, notification, rotation, process recreation, offline use, LAN discovery, manual IP, and conflict resolution.

- [ ] **Step 3: Run accessibility checks**

Verify TalkBack labels, keyboard navigation on tablet, 200% font scale, minimum 48dp targets, reduced motion, dark theme contrast, status announcements, and that playback controls expose state.

- [ ] **Step 4: Record exact evidence**

For every row record device/API, build hash, result, timestamp, and defect link or commit. No row may say “not tested”.

- [ ] **Step 5: Commit verified fixes and matrix**

```powershell
git add src src-tauri docs/verification/release-matrix.md
git commit -m "test: complete android and windows release matrix"
```

### Task 3: Finish user and developer documentation

**Files:**
- Modify: `README.md`
- Modify: `docs/USER_GUIDE.md`
- Modify: `docs/DEVELOPMENT_GUIDE.md`
- Create: `docs/ANDROID_INSTALL.md`
- Create: `docs/LAN_SYNC_TROUBLESHOOTING.md`

- [ ] **Step 1: Document Android installation**

Include minimum Android version, APK installation, notification permission, importing through the system picker, API Key storage, private data location behavior, and uninstall consequences.

- [ ] **Step 2: Document pairing and sync**

Include enabling Windows host, private-network firewall, discovered device and manual IP flows, six-digit pairing, automatic triggers, conflict choice, revocation, and the explicit list of data never synchronized.

- [ ] **Step 3: Document developer setup**

Include Java 17, SDK/NDK environment variables, Rust targets, `tauri android init/dev/build`, emulator/ADB workflow, Media3 module, Android plugin bridge, sync protocol versioning, and both release commands.

- [ ] **Step 4: Check commands from a clean shell**

Run every documented command in order. Expected: no missing environment variable, path, package, or implicit manual step except release signing secrets.

- [ ] **Step 5: Commit**

```powershell
git add README.md docs
git commit -m "docs: add android installation and lan sync guides"
```

### Task 4: Produce final artifacts and completion report

**Files:**
- Create: `docs/verification/release-report.md`
- Do not commit: keystore, passwords, APK/AAB/EXE binaries

- [ ] **Step 1: Run final clean verification**

```powershell
git status --short
powershell -ExecutionPolicy Bypass -File scripts/verify-release.ps1
npm run android:release
```

Expected: clean source tree before build; all tests pass; Windows EXE, signed APK, and signed AAB exist.

- [ ] **Step 2: Install the exact release APK**

Run:

```powershell
$releaseApk = Get-ChildItem src-tauri\gen\android\app\build\outputs\apk\release\*.apk | Select-Object -First 1 -ExpandProperty FullName
if (-not $releaseApk) { throw "Release APK not found" }
adb install -r $releaseApk
```

Verify import, local reading, MiMo streaming, background playback, pairing, automatic sync, manual sync, and conflict selection using the release build.

- [ ] **Step 3: Record artifact hashes**

Use `Get-FileHash -Algorithm SHA256` for EXE, APK, and AAB. Record filenames, sizes, hashes, app version, Git commit, Rust/Node/Java/SDK versions, device used, and final matrix result in `release-report.md`.

- [ ] **Step 4: Commit the report**

```powershell
git add docs/verification/release-report.md
git commit -m "docs: record android release artifacts"
git status --short
```

Expected: clean working tree and all completion criteria in the design specification satisfied.
