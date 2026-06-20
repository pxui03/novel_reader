# Release report

Status: source-complete candidate; signed distribution artifacts require release keystore variables and a physical-device acceptance run.

## Automated gates

- Frontend tests/build
- Rust formatting and tests
- Windows release compilation
- Android debug compilation
- Android release signing guard

Run `scripts/verify-release.ps1` to regenerate artifact paths, sizes and SHA-256 hashes. Run `npm run android:release` only after supplying the four signing environment variables documented in `.env.release.example`.

Unsigned APK/AAB files and local EXE binaries are build outputs and are not committed.

## Latest local verification

Date: 2026-06-20

- `scripts/verify-release.ps1`: pass
- Frontend: 3 test files / 4 tests passed; TypeScript and Vite build passed
- Rust: formatting passed; 30 tests passed
- Windows EXE: 18,889,728 bytes; SHA-256 `59BD6ACFD4635EEB1763437A7521F94E4EF8F60EBDE9D5725C9ED2B27AE120DD`
- Android universal debug APK: 961,111,127 bytes; SHA-256 `32F342BF1465B791ECBE703D42664B49FB16B4C43BDDEC0EEE89F8580F96A1E5`
- Android release guard: pass; an unsigned release was rejected with the documented missing-variable error
- Connected Android devices: none; signed APK/AAB generation and physical-device acceptance remain pending external gates

Hashes identify this local build only and will change after a new commit or rebuild.
