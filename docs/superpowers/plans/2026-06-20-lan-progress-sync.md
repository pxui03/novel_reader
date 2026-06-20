# LAN Progress Sync Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Synchronize only matched-book reading progress between a running Windows host and paired Android clients on the same LAN, with explicit conflict resolution and no data loss.

**Architecture:** A platform-neutral sync domain implements revisions and conflicts. Windows hosts a signed local HTTP API and advertises it with mDNS; Android discovers, pairs, signs requests, and queues local dirty progress for retry.

**Tech Stack:** Rust, rusqlite, axum, mdns-sd, reqwest, HMAC-SHA256, React/TypeScript

---

### Task 1: Implement sync domain and database migration

**Files:**
- Create: `src-tauri/src/sync/mod.rs`
- Create: `src-tauri/src/sync/domain.rs`
- Create: `src-tauri/src/sync/repository.rs`
- Modify: `src-tauri/src/storage.rs`
- Modify: `src-tauri/src/models.rs`

- [ ] **Step 1: Write failing resolution tests**

```rust
#[test]
fn one_dirty_side_wins_without_conflict() {
    assert!(matches!(resolve(false, true, 4, 4), Resolution::UseClient));
    assert!(matches!(resolve(true, false, 4, 4), Resolution::UseHost));
}

#[test]
fn two_dirty_sides_create_conflict() {
    assert!(matches!(resolve(true, true, 4, 4), Resolution::Conflict));
}

#[test]
fn stale_clean_client_receives_host() {
    assert!(matches!(resolve(false, false, 5, 4), Resolution::UseHost));
}
```

- [ ] **Step 2: Verify failure, then implement exhaustive resolution**

```rust
pub enum Resolution { NoChange, UseHost, UseClient, Conflict }

pub fn resolve(host_dirty: bool, client_dirty: bool, host_revision: i64, client_base: i64) -> Resolution {
    match (host_dirty, client_dirty, host_revision == client_base) {
        (false, false, true) => Resolution::NoChange,
        (false, false, false) => Resolution::UseHost,
        (false, true, true) => Resolution::UseClient,
        (true, false, _) => Resolution::UseHost,
        (true, true, _) | (false, true, false) => Resolution::Conflict,
    }
}
```

- [ ] **Step 3: Add idempotent tables**

Create `paired_devices`, `sync_progress`, `sync_conflicts`, and add `sync_dirty`/`sync_base_revision` to playback state. Store device secrets through `CredentialStore`, never in SQLite.

- [ ] **Step 4: Test transactions and idempotency**

Test two `init_db` calls, retrying the same client mutation id, resolving a conflict twice, and a forced transaction failure. Expected: no duplicate revisions and no partial progress update.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src
git commit -m "feat: add revisioned progress sync domain"
```

### Task 2: Add signed pairing and request authentication

**Files:**
- Create: `src-tauri/src/sync/auth.rs`
- Create: `src-tauri/src/sync/protocol.rs`
- Test: `src-tauri/src/sync/auth.rs`

- [ ] **Step 1: Write signature and replay tests**

Test that a signature changes with method/path/body/nonce, altered bodies fail verification, a nonce is accepted once, expired timestamps fail, and revoked devices fail.

- [ ] **Step 2: Implement canonical signatures**

Sign UTF-8 bytes of:

```text
protocolVersion\nmethod\npath\ntimestamp\nnonce\nsha256(body)
```

Use HMAC-SHA256, constant-time verification, a 5-minute clock window, and a bounded nonce cache. The six-digit pairing code expires after 5 minutes and locks for 60 seconds after five failures.

- [ ] **Step 3: Define versioned protocol DTOs**

```rust
pub const SYNC_PROTOCOL_VERSION: u16 = 1;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressDto {
    pub book_fingerprint: String,
    pub chapter_fingerprint: String,
    pub paragraph_index: i64,
    pub chapter_progress: f64,
    pub reading_mode: String,
    pub segment_index: i64,
    pub segment_time: f64,
    pub speed: f64,
    pub base_revision: i64,
    pub mutation_id: String,
    pub updated_at: String,
}
```

- [ ] **Step 4: Commit**

```powershell
git add src-tauri/src/sync
git commit -m "feat: authenticate lan sync requests"
```

### Task 3: Implement the Windows host and discovery

**Files:**
- Create: `src-tauri/src/sync/host.rs`
- Create: `src-tauri/src/sync/discovery.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src-tauri/Cargo.toml`

- [ ] **Step 1: Add host API integration tests**

Start the router on loopback with an in-memory repository. Test `GET /v1/info`, pairing start/finish, signed `POST /v1/progress`, `GET /v1/conflicts`, conflict resolution, device list, and revocation.

- [ ] **Step 2: Verify failure, then implement routes**

All state-changing routes require signed requests except pairing. Bind only private-network interfaces, cap JSON bodies at 64 KiB, return structured codes, and shut down with the application.

- [ ] **Step 3: Advertise with mDNS**

Advertise `_mimo-reader._tcp.local.` with instance name, port, protocol version, and non-secret device ID. Do not advertise book names, API keys, pairing codes, or progress.

- [ ] **Step 4: Add Windows controls**

Add Tauri commands to enable/disable host, get status, create pairing code, list/revoke devices, and list/resolve conflicts. Default host state is off until the user enables it.

- [ ] **Step 5: Verify firewall and lifecycle**

Test start/stop repeatedly, port collision, app exit, private/public Windows network profile, invalid signatures, and 100 repeated nonce attempts.

- [ ] **Step 6: Commit**

```powershell
git add src-tauri
git commit -m "feat: host progress sync on windows lan"
```

### Task 4: Implement Android discovery, pairing, and durable retries

**Files:**
- Create: `src-tauri/src/sync/client.rs`
- Modify: Android `AndroidManifest.xml`
- Modify: `src-tauri/src/commands.rs`
- Modify: `src/platform/types.ts`
- Modify: `src/platform/tauri.ts`

- [ ] **Step 1: Write client tests against loopback host**

Test discovery result parsing, manual address validation, successful pairing, bad code, host unavailable, signed push/pull, idempotent retry, and protocol mismatch.

- [ ] **Step 2: Implement client state machine**

Use states `disconnected`, `discovering`, `pairing`, `connected`, `syncing`, `conflict`, and `error`. Retry transient failures at 2s, 5s, 15s, 30s, then every 2 minutes; foreground/manual sync resets backoff.

- [ ] **Step 3: Add Android network permissions**

Add `INTERNET`, `ACCESS_NETWORK_STATE`, `ACCESS_WIFI_STATE`, and `CHANGE_WIFI_MULTICAST_STATE`. Acquire multicast lock only while discovering and always release it.

- [ ] **Step 4: Wire automatic triggers**

Trigger sync on book open, debounced progress save (2 seconds), reader exit, Android foreground, and manual request. Coalesce pending mutations per book to the latest value.

- [ ] **Step 5: Commit**

```powershell
git add src src-tauri
git commit -m "feat: sync android reading progress over lan"
```

### Task 5: Add sync center and conflict UI

**Files:**
- Create: `src/features/sync/SyncCenter.tsx`
- Create: `src/features/sync/ConflictDialog.tsx`
- Create: `src/features/sync/sync-store.ts`
- Create: `src/features/sync/sync-store.test.ts`
- Modify: navigation components
- Modify: `src/styles.css`

- [ ] **Step 1: Test state transitions**

Test discovered host selection, pairing-code validation, status updates, manual address, retry, device revocation, and conflict choice. Invalid pairing code must not call the backend.

- [ ] **Step 2: Implement approved UI**

Phone bottom navigation and tablet rail both expose `同步`. Show discovered computers, manual IP/port, pairing form, last sync time, paired devices, manual sync, and conflict cards comparing chapter/paragraph/percentage/time.

- [ ] **Step 3: Verify non-blocking behavior**

Disconnect Wi-Fi while reading and while TTS plays. Expected: a status indicator changes, reading/playback continue, local saves remain dirty, and reconnect syncs without a modal unless conflict exists.

- [ ] **Step 4: Commit**

```powershell
git add src
git commit -m "feat: add progress sync and conflict interface"
```

### Task 6: LAN sync completion gate

**Files:**
- Create: `docs/verification/lan-sync.md`
- Modify: `docs/USER_GUIDE.md`
- Modify: `docs/DEVELOPMENT_GUIDE.md`

- [ ] **Step 1: Run all automated tests and both builds**

Run `npm test`, `npm run build`, `cargo test`, Windows no-bundle build, and Android debug build. Expected: PASS.

- [ ] **Step 2: Run the two-device matrix**

Verify Windows-only update, Android-only update, both dirty conflict, unmatched book, changed chapter structure, host shutdown, Wi-Fi change, wrong PIN, revoked device, replayed request, manual IP, and automatic foreground sync.

- [ ] **Step 3: Record and commit**

```powershell
git add docs
git commit -m "docs: verify lan progress synchronization"
```

