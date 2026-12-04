# ExpenseML Phase 1 — Platform and Data-Security Spike

**Status:** Compatibility research complete; native prototype blocked by missing toolchains

**Checked:** 2026-11-30

**Branch:** `offline-phase1-platform-spike`

## 1. Scope and repository reconciliation

This phase investigates and prototypes a Tauri 2 + React/Vite + SQLite foundation for Windows and Android. It is not the offline application implementation. No authentication, cloud configuration, production schema, local database, transaction record, or model artifact was changed.

The local `main` branch was at `fe726fd0a6da0ac2079929f834acf6a408f3ed3f`. A read-only `git ls-remote origin refs/heads/main` returned the same commit, so local `main` was current with GitHub at the time checked. No fetch, pull, merge, or reset was needed. Work was moved to the new `offline-phase1-platform-spike` branch before adding Phase 1 documents; `main` was not modified.

Pre-existing work was preserved:

- `VERIFICATION_GUIDE.md` has a pre-existing unstaged change (a trailing comma in the dependency-install command).
- `AGENT_INSTRUCTIONS.txt`, `PROJECT_CONTEXT.txt`, `ExpenseML_DESIGN_SYSTEM.md`, and the Phase 0 `OFFLINE_ARCHITECTURE_AUDIT.md` are untracked local files.
- No staged changes were present at inspection time.
- Local SQLite files were not opened. No transaction data was read or changed.

The Phase 0 findings were rechecked against the current frontend package, Vite configuration, deployment configuration, current Git commit, and worktree status. The approved Phase 1 decisions supersede the open design questions in the earlier audit: the offline product has one local workspace per installation, no account flow, and does not migrate beta data automatically.

## 2. Versions and tools observed locally

| Component | Observed state | Result |
|---|---|---|
| Node.js | `v24.13.0` | Meets the current Vite 8 documented Node requirement (`20.19+` or `22.12+`). |
| npm | `11.6.2` | Available. |
| Vite | `8.3.4` installed in `frontend` | Tauri documents Vite as a supported/recommended SPA integration. |
| Rust / Cargo | Not found | Blocks Tauri compilation. |
| Tauri CLI | Not installed | No native project has been initialized. |
| Visual Studio | Community installation exists at `E:\Visual Studio\Community` | The MSVC C++ component and `cl.exe` were not found; the required C++ workload is not available. |
| WebView2 Runtime | `158.0.4370.45` registered | Present. |
| Java | `25.0.2` installed | Present, but `JAVA_HOME` is unset; Android Studio's bundled JBR should be used for a reproducible Android setup. |
| Android Studio / SDK / NDK | Not found; `ANDROID_HOME`, `NDK_HOME`, and `JAVA_HOME` unset | Blocks Android setup and build. |
| Android tools | `adb`, `sdkmanager`, `avdmanager`, and `gradle` not found | Blocks Android device/emulator testing. |

No dependency was installed. `frontend/package.json` and its lockfile were not changed.

## 3. Tauri 2 compatibility findings

### React/Vite frontend

Tauri is frontend-agnostic and its current guidance recommends Vite for SPA frameworks such as React. The existing frontend is therefore a compatible starting point; it does not need replacement. Tauri's Vite configuration expects a dev URL, build hooks, and a static `dist` directory. A native configuration can live under `frontend/src-tauri` so the Vercel website remains an independent target.

Important separation: the current React application initializes web authentication and its pages call the remote API. Wrapping it does not make those features offline. A technical shell test would need a narrowly isolated prototype route/component that uses only disposable local data, without changing the existing web routes or removing hosted-beta authentication.

### Windows

Tauri's Windows development prerequisites are Microsoft C++ Build Tools with **Desktop development with C++**, plus WebView2. WebView2 is present on this machine, but Rust/Cargo and the MSVC compiler are absent. Visual Studio Community itself is installed, so the likely missing step is adding the C++ workload and Windows SDK through Visual Studio Installer—not reinstalling the frontend.

Tauri's prerequisite guide says WebView2 is included with Windows 10 version 1803 and later; the machine also has a registered WebView2 Runtime. MSI packaging has an additional optional VBSCRIPT prerequisite; it is not needed for a basic development launch.

### Android

Tauri 2 documents Android as a supported target. Its Android prerequisites include Android Studio and SDK Manager components:

- Android SDK Platform
- Android SDK Platform-Tools
- NDK (Side by side)
- Android SDK Build-Tools
- Android SDK Command-line Tools

The environment also needs `JAVA_HOME`, `ANDROID_HOME`, and `NDK_HOME`, plus Rust Android targets. None of Android Studio, SDK/NDK, or those environment variables is present here. Java alone is insufficient to build or test an Android app.

For emulator/device testing, install and start an Android emulator or connect a physical device with Developer Options and USB debugging enabled. The installed APK/AAB—not the development server—must be used for an airplane-mode test. Tauri's mobile development flow uses a dev server; that is not proof of standalone offline operation.

### App-private paths and permissions

Tauri exposes app data and app-local-data directory resolvers. On Android, the documented user directories resolve inside the application's sandbox and are not shared with other apps. The SQL plugin documents SQLite database paths relative to Tauri's `AppConfig` base directory. Resolve paths through Tauri at runtime; do not hardcode a Windows or Android filesystem path.

No broad external-storage permission is needed for an app-private database. If a later, user-triggered import/export uses the native dialog, Android returns a content URI and the app should use the selected document rather than request broad storage access. SQL plugin access is governed by Tauri capabilities; its default set permits read operations and connection load/close, while mutations require an explicit execute permission. For financial records and encryption keys, a narrow native command/repository boundary is preferable to giving every frontend view unrestricted SQL access.

### Android lifecycle

The generated Tauri Android activity forwards `onCreate`, `onResume`, `onPause`, `onStop`, and `onDestroy` to Tauri's plugin manager. This provides lifecycle hooks to native plugins; it does not guarantee that the operating system will call a graceful shutdown hook before killing a suspended process.

The prototype must therefore commit every user operation, use short database transactions, close/checkpoint safely for backups, and reopen/validate the database after process restart. It must test pause/resume and process death; lifecycle documentation alone is not a persistence test.

## 4. SQLite and encryption findings

### Standard Tauri SQL plugin

The official SQL plugin is backed by SQLx and its current v2 repository README lists SQLite support on Windows and Android. It supports versioned migrations registered in Rust and applies them transactionally. The documented connection string resolves relative paths under Tauri's `AppConfig` base directory.

Its documentation does **not** document a released SQLCipher key option. The plugin's SQLCipher feature request remains open, and the related PR `tauri-apps/plugins-workspace#2553` was still open when checked. A community fork/PR is not a production dependency recommendation. Even if a pragma/key option becomes available, it must be confirmed to link SQLCipher—not stock SQLite—and tested on both requested platforms.

Conclusion: the standard plugin is a good candidate for a plain-SQLite CRUD/migration smoke test, but it does not by itself satisfy the approved production encryption requirement. The secure prototype should evaluate a small Rust repository/plugin using SQLCipher directly, or another maintained encrypted SQLite implementation, rather than silently treating app-private storage as database encryption.

### Key-storage design candidate

For a future encrypted database:

1. Generate a random database key once using the operating-system cryptographic random source.
2. Keep the raw key out of JavaScript, source files, logs, environment files, and SQLite metadata.
3. Wrap/protect the key with a platform-specific protector: Windows DPAPI using the current user's scope; Android Keystore using a non-exportable key that encrypts/wraps the database key. Android hardware-backed protection is device-dependent and must be checked at runtime; do not claim every device has a hardware-backed key.
4. Pass the unwrapped database key only across the native Rust/Android boundary needed to open SQLCipher; minimize its in-memory lifetime.
5. If the key is unavailable or authentication/decryption fails, fail closed with a clear recovery message. Never create a new database over the existing file or silently fall back to plaintext SQLite.
6. Design a separate user-initiated encrypted backup format. A device-bound DPAPI/Keystore key generally cannot unlock a backup on a different device. Cross-device restore therefore needs a separately protected export key (for example, a user-supplied passphrase-derived key) or another explicitly approved recovery design.

The official Tauri Stronghold plugin is a cross-platform secret-management option, but its API requires a password-hash function and its example stores a salt file in app-local storage. That alone does not demonstrate that the database key is protected by DPAPI or Android Keystore. It may be used only after its unlock secret is itself protected appropriately and the key-loss/backup behavior is tested.

SQLCipher and key handling were not built or tested in this environment. No encryption claim is made.

## 5. Installation and build instructions

The following are prerequisites/instructions only; they were **not** run here.

### A. Rust toolchain

1. Install Rust using the official Windows installer at [rustup.rs](https://rustup.rs/), selecting the MSVC host toolchain (`x86_64-pc-windows-msvc` for a typical 64-bit Windows machine).
2. Open a new PowerShell window and run:

```powershell
rustup update stable
rustup default stable-x86_64-pc-windows-msvc
rustc --version
cargo --version
```

The current SQL plugin v2 repository README lists Rust 1.94 as its minimum, while the SQL documentation page still lists 1.90; Stronghold's documentation lists 1.90. Use Rust stable 1.94 or newer to satisfy the higher SQL-plugin requirement.

### B. Windows C++ workload

1. Open **Visual Studio Installer** and modify the existing `E:\Visual Studio\Community` installation.
2. Select **Desktop development with C++**, including the MSVC x64/x86 build tools and Windows 10/11 SDK.
3. Confirm `cl.exe` is present from a Visual Studio Developer PowerShell. WebView2 Runtime is already detected on this computer.

### C. Android toolchain

1. Install Android Studio from the [Android Developers site](https://developer.android.com/studio); keep its bundled JBR.
2. In **SDK Manager**, install an Android SDK Platform, Platform-Tools, NDK (Side by side), SDK Build-Tools, and SDK Command-line Tools.
3. Set `JAVA_HOME` to `<Android Studio install>\jbr`, `ANDROID_HOME` to the SDK root (normally `%LOCALAPPDATA%\Android\Sdk`), and `NDK_HOME` to the installed side-by-side NDK directory. Restart terminals after setting them.
4. Add the supported Rust Android targets:

```powershell
rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android
```

5. Verify the setup with `adb devices` and `npx tauri info` after the Tauri CLI has been added.

### D. Add Tauri to the existing Vite frontend

After the native prerequisites are installed, from `E:\ExpenseML\frontend`:

```powershell
npm install --save-dev @tauri-apps/cli@^2
npx tauri init
```

Configure Tauri to use `npm run dev`, `npm run build`, Vite's `http://localhost:5173`, and `../dist`; configure Vite to ignore `src-tauri` when watching files. Keep this as an additional native target—do not replace the Vercel website or alter its API rewrites.

Then initialize Android and launch/build:

```powershell
npx tauri dev
npx tauri android init
npx tauri android dev
npx tauri android build
```

Use `npx tauri android build` to generate APK/AAB outputs, install the resulting APK on an emulator/device, force-stop/relaunch it, then repeat the persistence/encryption checks with network disabled. Do not consider the Android `dev` session's development-server connection an offline test.

The frontend package installation and `npx tauri init` are intentionally deferred; running them now would create/change project files without the required Rust/Android build environment.

## 6. Prototype test results

| Check | Status | Evidence / reason |
|---|---|---|
| Worktree and branch reconciliation | **PASS** | Local base commit equals remote `main`; existing staged/unstaged/untracked work was inspected and preserved. Work is on `offline-phase1-platform-spike`. |
| Node/Vite compatibility | **PASS** | Node `24.13.0`, Vite `8.3.4`; current Vite docs require Node `20.19+` or `22.12+`. |
| Tauri 2 supports Vite/React | **PASS — documentation only** | Current Tauri frontend guidance recommends Vite SPA integration. No native build was performed. |
| Tauri Windows build prerequisites | **BLOCKED** | WebView2 is present, but Rust/Cargo and MSVC C++ build tools are missing. |
| Tauri Android prerequisites | **BLOCKED** | Android Studio, SDK/NDK, `adb`, and Android environment variables are missing. |
| Native shell launch on Windows | **BLOCKED** | No Tauri project/CLI or Rust toolchain; no launch attempted. |
| Native shell launch on Android | **BLOCKED** | No Android SDK/NDK/emulator/device toolchain; no launch attempted. |
| Disposable SQLite create/table/insert/read/update/delete | **BLOCKED** | No Tauri SQL/native project exists and Rust is unavailable. No actual CRUD result is claimed. |
| Foreign keys, indexes, versioned migrations | **BLOCKED** | Plugin documentation describes migrations, but the required database behavior has not been executed. |
| Persistence after process restart | **BLOCKED** | No native app/database was built or launched. |
| SQLCipher encryption/wrong-key behavior | **BLOCKED** | Standard plugin docs do not establish encryption; no SQLCipher-linked implementation was built. |
| DPAPI/Android Keystore key storage and missing-key behavior | **BLOCKED** | No platform integration was built or tested. |
| Encrypted backup/restore | **BLOCKED** | Backup format, cross-device key recovery, and restore path remain design/test work. |
| Network-disabled Windows and Android operation | **BLOCKED** | No installable app exists to test. |
| ML portability research | **PASS — research only** | Conversion/runtime candidates and parity risks are documented in `OFFLINE_ML_PORTABILITY.md`; no model was converted or changed. |

## 7. References

- [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)
- [Tauri create project / manual setup](https://v2.tauri.app/start/create-project/)
- [Tauri Vite integration](https://v2.tauri.app/start/frontend/vite/)
- [Tauri SQL plugin](https://v2.tauri.app/plugin/sql/)
- [Tauri SQL plugin v2 repository README](https://github.com/tauri-apps/plugins-workspace/blob/v2/plugins/sql/README.md)
- [Tauri Stronghold plugin](https://v2.tauri.app/plugin/stronghold/)
- [Tauri path API and Android app sandbox](https://v2.tauri.app/reference/javascript/api/namespacepath/)
- [Tauri Android activity lifecycle hooks](https://github.com/tauri-apps/tauri/blob/dev/crates/tauri/mobile/android-codegen/TauriActivity.kt)
- [SQLCipher feature request](https://github.com/tauri-apps/plugins-workspace/issues/7) and [related PR](https://github.com/tauri-apps/plugins-workspace/pull/2553)
- [Microsoft DPAPI CryptProtectData](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)
- [Android Keystore system](https://developer.android.com/privacy-and-security/keystore)
- [Vite Node.js compatibility](https://vite.dev/guide/)

## 8. Phase 1 conclusion

Tauri 2 + React/Vite is a technically compatible direction, and the standard SQL plugin documents SQLite support for Windows and Android. This machine is **not currently able to build/test the native targets**, and the standard SQL plugin does not by itself meet the required encryption/key-storage design. No prototype was created because the requested environment support is absent.

Phase 1 remains **BLOCKED** until Rust, the Windows C++ workload, and Android Studio/SDK/NDK are installed. Even after that, encrypted SQLite and OS-protected key handling require a separate native prototype before production suitability can be claimed.
