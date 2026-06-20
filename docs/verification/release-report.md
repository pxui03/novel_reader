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
- Frontend: 3 test files / 3 tests passed; TypeScript and Vite build passed
- Rust: formatting passed; 30 tests passed
- Windows EXE: 18,889,728 bytes; SHA-256 `5BA626B836DD00DC56D120065784A91B825CC03AC69290CE0A8F373EC92B3D2D`
- Android universal debug APK: 765,120,161 bytes; SHA-256 `8AD94CD428F2395D6F624DE28F0BA0EEA74337C51F30670F93F1F19B91949F1E`
- Android release guard: pass; an unsigned release was rejected with the documented missing-variable error
- Connected Android devices: none; signed APK/AAB generation and physical-device acceptance remain pending external gates

Hashes identify this local build only and will change after a new commit or rebuild.
