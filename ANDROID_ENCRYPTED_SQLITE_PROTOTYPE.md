# ExpenseML Android Encrypted SQLite Prototype

**Status:** Android emulator prototype built and tested; not production-ready
**Target tested:** Android 17 / API 37, x86_64 emulator
**Branch:** `offline-phase1-platform-spike`

This is a disposable native prototype using fictional sample transactions only.
It is separate from the hosted web beta and does not use its authentication,
backend, or production database.

## Result summary

| Test | Result | Evidence |
|---|---|---|
| Android Rust test build and execution | **PASS** | Rebuilt and pushed the x86_64 Android test binary; 17 tests passed, 0 failed. |
| Protected-key file-write tests | **PASS** | `:app:testUniversalDebugUnitTest` ran 3 tests covering atomic publication, partial-write cleanup, and rename-failure cleanup; 3 passed, 0 failed. |
| Frontend production build | **PASS** | `npm run build` completed successfully. |
| Android debug APK build | **PASS** | `npx tauri android build --debug --target x86_64 --apk` exited 0 and produced `app-universal-debug.apk` for the x86_64 emulator. |
| Install and launch | **PASS** | Installed with `adb install -r` as `com.expenseml.app.debug`; existing app data remained present and the Android-only ExpenseML screens opened. |
| Local anomaly inference | **PASS** | ML Insights analyzed ₹1,500 Food on-device: Anomaly, score `-0.0424`, average `₹303.11`, Z-score `10.38`, matching the Python reference within test tolerance. |
| SQLCipher linkage and runtime version | **PASS** | The installed app displayed `SQLCipher 4.20.0 community` from `PRAGMA cipher_version`; initialization refuses to continue if the cipher version is empty. |
| Keystore security level | **PASS; hardware assurance not present** | The installed app displayed `KeyInfo: software`. The emulator did not report a trusted environment or StrongBox; hardware-backed protection is not claimed. |
| Prototype add/list/update/delete | **PASS** | The standalone prototype screen previously added, updated, listed, and deleted fictional samples. In the current Android ExpenseML screens, add/list is verified; Rust repository tests cover delete and filtering. |
| Persistence after process restart | **PASS** | After force-stop and relaunch, the Android Dashboard still showed the fictional `Offline smoke test` transaction (INR 12.34). |
| Wrong SQLCipher key | **PASS** | An on-emulator Rust test rejected a wrong key and verified that the encrypted database bytes did not change. |
| Non-initialization operations on a fresh directory | **PASS** | Rust test exercised `List`, `Add`, `Update`, and `Delete`; all returned not-initialized without creating database or key files. |
| Orphaned protected key | **PASS** | Rust test rejected a missing database with a key present without changing directory contents. The installed app also showed the pair-must-be-restored error when the database was temporarily renamed; it created no replacement. |
| Missing protected key | **PASS** | With the key temporarily renamed, the installed app showed “The protected database key is missing. The existing database was left unchanged.” The DB hash stayed `ba94cf5a4afa1f1c6a3402e57af33bca9b395c2c02b4f0bb8c82b9cd14339510`; the protected-key backup hash stayed `c781b619a436dc017cefa7352df61826fab3b80904998d15b2f369b89439588d`. Restoring the original files reopened the DB. |
| Partial key-file write and rename failures | **PASS** | JVM failure-injection tests verified that temporary files are cleaned up and no incomplete final key file is published. |
| Offline operation | **PASS** | With `adb shell cmd connectivity airplane-mode enable`, the app performed local anomaly analysis while `airplane_mode_on=1` and `Active default network: none`. The previously saved INR 12.34 fictional transaction remained after emulator restart. Airplane mode and Wi-Fi were restored to their original values (`0` and `1`). |
| Packaged Android backup rules | **PASS** | `aapt dump xmltree` confirmed `allowBackup=false`, root exclusions for legacy backup, cloud backup, and device transfer. |
| Physical-device / hardware-backed Keystore validation | **BLOCKED** | Only an x86_64 emulator was available. Its verified KeyInfo level was `software`; physical-device Keystore capability remains untested. |
| Other Android ABIs | **BLOCKED** | ARM64 compilation failed in the vendored OpenSSL build under the installed Windows/MSYS NDK 30 setup; the validated APK targets x86_64 only. |

The emulator was restored to airplane mode off. The database and protected-key
files remain in app-private storage, and the original files were not removed or
replaced. One fictional `Offline smoke test` record remains after the restart
check; no real financial records were used.

## Current Android application conversion stage

The Android entry point now loads an offline-only app shell before any auth
provider or auth-dependent component is mounted. It reuses the existing
Dashboard, Add Transaction, and Transaction History pages, with Android
transaction calls routed to the encrypted Rust repository. The web beta still
uses its original `BrowserRouter`, `AuthProvider`, and API path; Windows Tauri
startup still uses the standalone prototype screen.

Android requests that would otherwise use the web API are blocked before
`fetch`, and Google Fonts network links were removed so the Android UI uses
local system-font fallbacks. The first UI slice was installed on the x86_64
emulator: adding a fictional transaction updated the dashboard and history,
and it remained visible after force-stop/relaunch with Wi-Fi disabled and no
active default network. The shell's airplane-mode broadcast was denied, so
this is not recorded as a successful system airplane-mode toggle.

Model 1 anomaly analysis now runs locally through a Rust scorer using the
exported existing IsolationForest and category statistics, plus the existing
personal modified-Z path over local same-category expense history. It was parity-tested against Python and exercised from the Android ML Insights
UI. Model 2 (next-day spending forecast) and Model 3 (seven-day cash-flow
forecast) are bundled and run locally from encrypted transaction history. The
current emulator database has one date of history, so the app reports
insufficient forecast history. This stage does not claim that the complete
offline application is finished.

Model 3 (seven-day cash-flow forecasting) now has a native Rust implementation
as well. It uses the existing StandardScaler and LinearRegression parameters
exported from `cashflow_forecaster.joblib`, plus a Rust implementation of the
36-feature cleaner/pipeline. It preserves no-data, insufficient-history,
baseline-only and learned-model statuses. Python parity fixtures and Android
Rust tests pass for the implemented scenarios.

The Model 2 Rust parity suite passed 22 tests on the x86_64 emulator, and the
Python forecast suite passed 4 tests. The installed x86_64 debug APK started
after a force-stop/relaunch with Wi-Fi disabled and no active default network.
ML Insights displayed the insufficient-history state (`1 / 29 days`). The
emulator shell denied the airplane-mode broadcast; no successful system
airplane-mode toggle is claimed.

## Implementation

### SQLCipher

Rust uses `rusqlite` 0.43.0 with the
`bundled-sqlcipher-vendored-openssl` feature. The lockfile resolves
`libsqlite3-sys` 0.40.0. This links the SQLCipher-enabled SQLite build into the
native application rather than relying on Android's system SQLite.

Database initialization applies the key before querying `sqlite_master`, then
reads `PRAGMA cipher_version` and refuses to continue if no cipher version is
reported. The installed application returned `4.20.0 community`. There is no
plaintext SQLite fallback.

The disposable, version-1 `prototype_transactions` table stores:

- Integer primary-key ID
- Description (up to 120 characters)
- Amount as integer paise
- Category (up to 40 characters)
- UTC creation timestamp

An index covers `created_at`. Rust commands provide only initialize, list, add,
update, and delete operations. No production transaction schema was introduced.

Schema version 2 adds a separate encrypted `transactions` table for local
ExpenseML fields (date, name, integer-paise amount, category, accounts, type,
note, and future anomaly-result fields). The migration is additive and retains
the version-1 prototype table and its rows.

### Android Keystore and key flow

1. Kotlin generates a 32-byte database key with `SecureRandom` on first use.
2. Android Keystore creates an AES-256 key for `AES/GCM/NoPadding`, configured
   for encrypt/decrypt and randomized encryption. The plugin checks that the
   Keystore key is non-exportable.
3. The raw database key is wrapped with AES-GCM. Only a 64-byte protected blob
   is written to the app-private key file: a 4-byte format marker, 12-byte IV,
   and encrypted key plus authentication tag.
4. Kotlin passes the unwrapped bytes directly to Rust over JNI. The raw key is
   not sent through the React/Tauri JavaScript interface, source configuration,
   environment variables, or logs. Kotlin and Rust zeroize their temporary key
   buffers after use.
5. On restart, the plugin unwraps the same key with the Keystore alias and
   reopens the existing SQLCipher database.
6. Initialization reports the Keystore key's `KeyInfo` security level. The app
   displays the returned level and does not infer hardware protection from the
   key being non-exportable.

The Android emulator successfully wrapped and unwrapped the key after process
termination and restart. A `trusted_environment` or `strongbox` `KeyInfo`
security level indicates secure hardware; `software` does not. Emulator success
does not prove that the key is hardware-backed on a physical Android device.
The tested emulator actually reported `software`, so this run provides no
hardware-backed Keystore assurance.

### Protected-key file writes

The wrapped blob is written to a uniquely created temporary file in the same
private directory, flushed with `FileDescriptor.sync()`, then published with
Android's same-filesystem atomic `Os.rename()` while plugin operations are
synchronized. If writing or renaming fails, the temporary file is removed and
the database operation returns an error. JVM tests inject partial-write and
rename failures to check cleanup and that no incomplete final key file appears.

### Android backup policy

The generated Android manifest disables app backups with `android:allowBackup`
and supplies both legacy full-backup rules and Android 12+ data-extraction
rules. The app's private root directory is excluded from cloud backup and
device-to-device transfer because the encrypted database cannot be reopened
without its non-exportable Keystore key. This policy deliberately favors
preventing an unusable or misleading backup over silently restoring only part
of the database/key pair. No backup/restore feature is implemented.

### Storage locations observed

Tauri resolves the database directory at runtime with
`app.path().app_local_data_dir()`; the path is not hardcoded in the Rust
command. For the installed debug package, that resolved to:

```text
/data/user/0/com.expenseml.app.debug/
```

Observed files:

```text
/data/user/0/com.expenseml.app.debug/prototype-transactions.sqlcipher
/data/user/0/com.expenseml.app.debug/prototype-transactions.key.android-keystore
```

The encrypted database was 16,384 bytes. The protected-key blob was 64 bytes
with app-private file permissions (`0600`). The database SHA-256 before,
during, and after the missing-key test was:

```text
ba94cf5a4afa1f1c6a3402e57af33bca9b395c2c02b4f0bb8c82b9cd14339510
```

The final protected-key blob SHA-256 was:

```text
c781b619a436dc017cefa7352df61826fab3b80904998d15b2f369b89439588d
```

### Missing-key and wrong-key behavior

- Database exists, protected-key file missing: startup fails with
  “The protected database key is missing. The existing database was left
  unchanged.” The app does not generate a replacement key or database.
- Protected-key file exists, database missing: startup fails rather than
  creating a replacement database. Kotlin preflight and Rust independently
  enforce this pair check. On-device testing temporarily renamed the database,
  confirmed no new database appeared, verified the preserved backup hash, then
  restored the original and reopened it.
- If both files are absent, `List`, `Add`, `Update`, and `Delete` return
  `DATABASE_NOT_INITIALIZED`; Rust tests verified that none of them creates
  either file. Only `Initialize` may create a new key/database pair.
- Keystore cannot unwrap the protected blob: opening fails closed.
- Wrong SQLCipher key: the disposable Rust test verifies rejection and
  unchanged database bytes.
- Recovery requires the original Keystore key and protected blob. The
  prototype does not implement cross-device recovery or a user-controlled
  encrypted export format.
- Android Auto Backup and device transfer are disabled/excluded for the app
  root. Clearing app data, uninstalling, resetting the device, or losing the
  Keystore alias can permanently make the encrypted database unrecoverable.
  Recovery currently means restoring the complete pair only in the same app
  installation while its original Keystore key remains available.

## Build and installation

Observed build environment:

| Component | Version |
|---|---|
| Tauri CLI / Rust Tauri | 2.13.0 |
| `rusqlite` | 0.43.0 |
| `libsqlite3-sys` | 0.40.0 |
| SQLCipher runtime | 4.20.0 community |
| Android NDK | 30.0.16248370 |
| Android SDK platforms installed | 35, 36, 37 |
| Gradle wrapper | 9.9.2 |
| Java | 25.0.2 |
| Node.js / npm | 24.13.0 / 11.6.2 |

From the repository root in PowerShell:

```powershell
Set-Location .\frontend
npm run build

# These Android cross-build variables were used from Windows PowerShell.
$env:JAVA_HOME = "E:\Android\Android Studios\jbr"
$env:ANDROID_HOME = "E:\Android\AndroidSDK"
$env:ANDROID_SDK_ROOT = $env:ANDROID_HOME
$ndk = "E:\Android\AndroidSDK\ndk\30.0.16248370"
$ndkBin = Join-Path $ndk "toolchains\llvm\prebuilt\windows-x86_64\bin"
$env:ANDROID_NDK_HOME = $ndk
$env:ANDROID_NDK_ROOT = $ndk
$env:NDK_HOME = $ndk
$env:CARGO_TARGET_DIR = "D:\ExpenseML-cargo-target-offline"
$env:OPENSSL_SRC_PERL = "C:\msys64\usr\bin\perl.exe"
$env:TARGET_CC = "clang.exe"
$env:TARGET_AR = "llvm-ar.exe"
$env:CC_x86_64_linux_android = "clang.exe"
$env:AR_x86_64_linux_android = "llvm-ar.exe"
$env:CFLAGS_x86_64_linux_android = "--target=x86_64-linux-android24"
$env:CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER = "x86_64-linux-android24-clang.cmd"
$env:PATH = "$env:JAVA_HOME\bin;$ndkBin;E:\Android\AndroidSDK\platform-tools;C:\msys64\usr\bin;C:\Users\hp\.cargo\bin;$env:PATH"
npx tauri android build --debug --target x86_64 --apk

$apk = ".\src-tauri\gen\android\app\build\outputs\apk\universal\debug\app-universal-debug.apk"
adb install -r $apk
adb shell am start -n com.expenseml.app.debug/com.expenseml.app.MainActivity
```

The successful APK was
`frontend/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`
(316,082,817 bytes; x86_64 target). The Android NDK compiler commands are deliberately
PATH-resolved for this Windows/MSYS build; using fully qualified Windows
compiler paths caused MSYS `make` to remove backslashes. The final Tauri build
exited 0, then `adb install -r` updated the app without uninstalling it or
clearing its existing database and key.

The Rust Android test executable was built with:

```powershell
Set-Location .\frontend\src-tauri
cargo test --lib --target x86_64-linux-android --no-run --message-format short
```

It was pushed and run on the emulator with:

```powershell
adb push D:\ExpenseML-cargo-target-offline\x86_64-linux-android\debug\build\app\ed4891485613e031\out\app_lib-ed4891485613e031 /data/local/tmp/expenseml-android-sqlcipher-tests-correction
adb shell chmod 755 /data/local/tmp/expenseml-android-sqlcipher-tests-correction
adb shell /data/local/tmp/expenseml-android-sqlcipher-tests-correction --test-threads=1
```

Actual result:

```text
running 17 tests
test android_database::tests::authorized_first_initialization_creates_the_database ... ok
test android_database::tests::creates_sqlcipher_database_and_supports_crud ... ok
test android_database::tests::initialization_requires_authorization_to_create_a_missing_database ... ok
test android_database::tests::local_analysis_uses_only_same_category_history_on_or_before_the_date ... ok
test android_database::tests::local_transaction_validation_rejects_invalid_date_amount_and_transfer ... ok
test android_database::tests::local_transactions_support_crud_filters_and_expense_summary ... ok
test android_database::tests::missing_key_does_not_create_a_replacement_database ... ok
test android_database::tests::non_initialization_operations_on_a_fresh_directory_do_not_create_files ... ok
test android_database::tests::orphaned_key_is_rejected_without_changing_directory_contents ... ok
test android_database::tests::saved_expenses_store_python_reference_anomaly_results ... ok
test android_database::tests::transactions_persist_after_reopening_the_database ... ok
test android_database::tests::version_one_database_is_migrated_without_changing_prototype_rows ... ok
test android_database::tests::wrong_key_is_rejected_without_changing_the_database ... ok
test offline_anomaly::tests::constant_history_uses_global_model_and_unknown_category_stays_unknown ... ok
test offline_anomaly::tests::global_isolation_forest_matches_python_reference ... ok
test offline_anomaly::tests::personal_scale_fallbacks_match_python_reference ... ok
test offline_anomaly::tests::ten_expenses_select_personal_modified_z_and_nine_use_global_fallback ... ok

test result: ok. 17 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

The same APK was rebuilt and installed over the existing package with
`adb install -r`; the existing database was not removed. The installed ML
Insights screen returned the Python reference result for ₹1,500 Food. During
the airplane-mode check, the emulator reported `airplane_mode_on=1` and
`Active default network: none`; the local analyzer still returned the result.
The emulator was returned to airplane mode off and Wi-Fi on afterward.

The atomic protected-key file JVM suite was run from
`frontend/src-tauri/gen/android` with:

```powershell
.\gradlew.bat :app:testUniversalDebugUnitTest --no-daemon
```

Actual result: `BUILD SUCCESSFUL`. The XML test report recorded 3 tests,
0 failures, 0 errors, and 0 skipped.

The production frontend build was run from `frontend` with:

```powershell
npm run build
```

Actual result: Vite build completed successfully.

For the airplane-mode check, the emulator reported these values while the
fictional offline record was added and listed:

```text
adb shell settings get global airplane_mode_on  -> 1
adb shell settings get global wifi_on           -> 0
adb shell dumpsys connectivity                  -> Active default network: none
```

The emulator shell denied the optional `AIRPLANE_MODE` broadcast due to
permissions; the global setting was still `1`, Wi-Fi was off, and there was no
active network during the local database operation. The original network state
was restored and rechecked:

```powershell
adb shell settings put global airplane_mode_on 0
adb shell svc wifi enable
adb shell settings get global airplane_mode_on  -> 0
adb shell settings get global wifi_on           -> 1
adb shell dumpsys connectivity                  -> Active default network: 101
```

## Files and scope

Android implementation files include:

- `frontend/src-tauri/src/android_database.rs`
- `frontend/src-tauri/gen/android/app/src/main/java/com/expenseml/app/AndroidDatabaseKeyPlugin.kt`
- `frontend/src-tauri/src/lib.rs`
- `frontend/src-tauri/Cargo.toml` and `frontend/src-tauri/Cargo.lock`
- `frontend/src/pages/OfflinePrototype.jsx`
- `frontend/package.json` and `frontend/package-lock.json`
- Tauri-generated Android project under `frontend/src-tauri/gen/android/`

The package script alias `"tauri": "tauri"` is present because the generated
Gradle Rust task invokes `npm run tauri`. The Windows DPAPI database module
(`frontend/src-tauri/src/database.rs`) was not modified for the Android task.
No hosted-beta auth flow, backend, Render/Vercel/Neon configuration, production
database, or Python ML artifact was changed. No commit or push was made.

## Limitations and remaining work

- This is a debug-only x86_64 emulator prototype, not a production release.
- Physical-device behavior, ARM64, hardware-backed Keystore guarantees, and
  release signing remain untested. The tested emulator explicitly reported
  KeyInfo level `software`; the current all-ABI build is blocked on ARM64 by the
  vendored OpenSSL/NDK 30 Windows toolchain setup.
- Android Keystore keys are installation/device-bound. Uninstall, app-data
  clearing, device reset, or loss of the Keystore key can make the database
  unrecoverable. The database and protected blob must be preserved together.
- No production backup/restore, key migration, or full application schema is
  implemented.
- Android `minSdk` is 24 and `targetSdk`/`compileSdk` are 37 in the generated
  project; only API 37 was exercised.
- The Android build used MSYS Perl at `C:\msys64\usr\bin\perl.exe` and the
  NDK's API-24 x86_64 compiler wrapper. Strawberry Perl remains a dependency
  for the separate Windows vendored OpenSSL build documented in the Windows
  prototype report; it was not needed for this Android build.
- Sample records are fictional. The pre-existing `Offline smoke test` record
  remains in the emulator database; temporary Phase 4 test records were
  deleted. Do not enter real financial records in this prototype.

## Phase 4 — offline transactions, integrity, and export

The Android transaction repository is now at SQLCipher schema version 3.
The version-2 migration adds a nullable UUID `request_id` and unique partial
index. Retrying a create with the same ID and payload returns the existing
transaction, while reusing the ID with a different payload fails validation.
This avoids duplicate insertion on retries without suppressing valid
transactions that happen to have identical fields. Schema-v1 and schema-v2
migration paths are covered by Rust tests.

Transaction create, update, and delete validate dates, positive integer-paise
amounts, types, category/account rules, and text limits. Create/update and
their readback execute transactionally. Updates preserve the transaction ID
and recalculate expense anomaly metadata excluding the transaction being
edited. Dashboard totals and category/trend aggregates come from the full
local database rather than only the current 500-row page. Income, expenses,
and transfers are handled separately, and monthly totals use the year and
month together. Models 1, 2, and 3 read the current local transaction history
for subsequent inference; model artifacts and parameters were not altered.

Transaction History exports all local transactions to UTF-8 CSV (12 columns:
ID, date, description, amount, category, account, destination account, type,
note, anomaly status, anomaly score, and creation time). CSV quoting handles
commas, double quotes, and line breaks. The native Android bridge writes to
app-private cache and shares with a FileProvider read grant; no database,
encryption key, or credential is exported. Files older than 24 hours are
removed when a later export runs. No import is implemented; safe import still
requires explicit duplicate-resolution, validation, and all-or-nothing
recovery behavior.

**Tests and build:** the Android x86_64 Rust test binary passed **28/28**,
including create/read/edit/delete, validation, duplicate retry protection,
date/category/type changes, aggregation, deletion effects on model inputs,
CSV field escaping, migrations, and Model 1/2/3 regression cases. Python
Model 1/2/3 tests passed **27/27** under Python 3.14; 245 existing SQLAlchemy
`datetime.utcnow()` deprecation warnings were emitted. The frontend
`npm run build` and Android Gradle unit tests (3 tests) passed. The final
x86_64 debug APK build succeeded:

`frontend/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`

Size: **320,993,281 bytes**. It was reinstalled with `adb install -r`;
existing app data was preserved.

**Actual emulator UI check:** with Wi-Fi off and no active default network,
the existing app added a ₹42.50 expense (Dashboard total ₹54.84), edited it
to ₹46.75 income (expenses returned to ₹12.34 and income was shown
separately), deleted it, and returned to the original single transaction.
The CSV Sharesheet opened with a `transactions-<UUID>.csv` attachment.
ML Insights loaded offline and showed the expected insufficient-history state
for Models 2 and 3. A separate ₹5.67 transaction persisted across
force-stop/relaunch (two transactions, ₹18.01 expenses) and was then deleted.
The pre-existing fictional `Offline smoke test` row was retained. The final
APK was reinstalled and launched successfully; the emulator was restored to
airplane mode off, Wi-Fi on, and `Active default network: 103`.

The checks were performed on the x86_64 emulator only. Physical-device,
release signing, and recovery/import behavior remain unverified. The Phase 5
appendix below supersedes the earlier ARM64 status.

## Phase 5 — ARM64, security review, APK optimization, and release assessment

**ARM64 build:** the Rust library compiled for `aarch64-linux-android` with
NDK 30.0.16248370. The ARM64 debug APK was assembled with Gradle using that
prebuilt JNI library after stripping debug sections; the resulting APK is
**40,523,364 bytes**. The x86_64 stripped debug APK is **40,429,721 bytes**.
Both pass ZIP alignment and APK Signature Scheme v2 verification. They are
preserved at `D:\ExpenseML-phase5-stripped\optimized-arm64-debug.apk` and
`D:\ExpenseML-phase5-stripped\optimized-x86_64-debug.apk`. This validates
compilation and packaging, not execution on ARM64 hardware. No physical
device was attached.

**Size:** the preserved baseline x86_64 debug APK is **320,993,281 bytes**;
its `libapp_lib.so` was 160,207,840 bytes, and ZIP inspection found about
152.4 MB of zero-filled alignment padding. Stripping the staged x86_64 and
ARM64 native libraries reduced them to **33,162,768** and **33,256,408 bytes**.
The optimized x86_64 APK is smaller by **280,563,560 bytes** (about 87.4%).
No ML resource, trained model, or encryption dependency was removed. The
`keepDebugSymbols` rules were removed from the generated debug Gradle
configuration; `llvm-readelf` confirmed no `.debug_*` sections in the
packaged libraries.

**Encryption and lifecycle:** the app uses SQLCipher and a random 32-byte
database key wrapped by a non-exportable Android-Keystore AES-256-GCM key.
Missing or unwrappable key material is rejected rather than replaced, and
database/key mismatch paths are covered by the Rust tests. The manifest sets
`allowBackup=false`; both legacy backup and Android data-extraction rules
exclude the app root. The emulator's previously observed Keystore
`KeyInfo` is `software`, so hardware protection is not asserted. Restart
behavior was exercised in the earlier x86_64 emulator transaction validation;
device reboot, physical Keystore behavior, and uninstall/reinstall were not
tested in this phase. Uninstall/reinstall testing was avoided because it can
destroy access to app-private encrypted data. No database contents or key
were exported or inspected.

**Regression and release status:** the Android x86_64 emulator ran **28/28**
Rust tests, covering SQLCipher, transaction operations/migrations, and all
three offline models. Python Model 1/2/3 and transaction regressions passed
**31/31** (247 existing SQLAlchemy deprecation warnings); the frontend
production build passed; the Android Gradle JVM suite passed **3 tests**.
Only an x86_64 emulator was available, and no Phase 5 UI test was performed.

The x86_64 release Gradle assemble was attempted but failed from insufficient
space on E: during native-library/resource/Kotlin tasks. No release APK was
produced or signed. The generated Gradle configuration contains release
optimization/ProGuard settings but no explicit release signing configuration;
effective minification/R8 behavior remains unverified. The manifest requests
`INTERNET`, debug permits cleartext, release defaults cleartext to false, and
`tauri.conf.json` currently has `csp: null`; these are release-hardening items
to resolve and validate before distribution. The successful ABI-specific
debug APKs used prebuilt stripped JNI libraries and do not constitute release
qualification.
