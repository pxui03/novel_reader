# Release verification matrix

Date: 2026-06-20

| Target | Check | Result | Evidence |
|---|---|---|---|
| Shared | Frontend tests and TypeScript/Vite build | Pass | `npm test`, `npm run build` |
| Shared | Rust parser, migration, fingerprint, auth, discovery, conflict and revocation tests | Pass | 30 tests |
| Windows x64 | Release compilation | Pass | `src-tauri/target/release/mimo_novel_reader.exe` |
| Android arm64/armv7/x86/x86_64 | Debug compilation | Pass | Universal debug APK compilation |
| Android release | Missing-signing-secret guard | Pass | Gradle rejected release with the documented four-variable error |
| Android release | Signed APK/AAB and physical-device acceptance | Pending external gate | Requires the release owner’s keystore and a connected Android device |
| Phone 390×844 | Bottom navigation, reader and player spacing | Pass | In-app browser responsive inspection |
| Tablet 600×960 | Rail navigation and chapter drawer | Pass | In-app browser responsive inspection |
| Tablet 840×960 | Permanent chapter list | Pass | In-app browser responsive inspection |
| Landscape 960×600 | Permanent chapter list; no horizontal overflow | Pass | In-app browser responsive inspection |

Physical-device behaviors requiring hardware—notification permission, lock-screen controls, headset removal, firewall prompts and two-device Wi-Fi pairing—must be recorded against the exact signed APK before public distribution. Automated compilation is not a substitute for that hardware gate.
