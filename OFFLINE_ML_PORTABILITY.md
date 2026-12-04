# ExpenseML Phase 1 — ML Portability Evaluation

**Status:** Models 1, 2 and 3 have local Android implementations

**Checked:** 2026-11-30
**Model 2 implementation update:** 2026-12-01
**Model 3 implementation update:** 2026-12-01

## 1. Scope and verified model artifacts

The artifacts were inspected read-only. Their observed classes and existing contracts are:

| Model | Verified class | Existing inference and data contract |
|---|---|---|
| Category anomaly detection | `IsolationForest` for the global fallback, plus a separate personal modified-Z-score calculation | `ml/anomaly_model.py` uses `ml/anomaly_model.pkl` and `ml/category_stats.pkl`. The personalized path uses same-category history with a 10-expense minimum and a one-sided upper-tail decision. Global prediction includes an upper-spending guard; the estimator's two-sided outlier signal must not be used by itself as the product's high-spending decision. |
| Next-day expense estimate | `GradientBoostingRegressor` | `ml/forecasting_model.py` and `ml/expense_forecasting_features.pkl` define 15 ordered features: lagged totals, rolling means, and calendar values. The code fills missing calendar dates and requires a usable 28-day lag. Training data is documented as synthetic. |
| Seven-day cash-flow forecast | scikit-learn `Pipeline(StandardScaler, LinearRegression)` | `ml/model3/predictor.py` and `ml/model3/models/model_metadata.json` define 36 features, category/income processing, exclusions, a seven-day output horizon, and 28-day minimum history. Metadata says synthetic training data (38 simulated users and 9,605 examples), with test R² about 0.146; this does not establish real-world predictive accuracy. |

Current checked-in `.pkl`/`.joblib` files are Python/scikit-learn artifacts; JavaScript and Rust cannot load them directly. The anomaly notebook is tracked, but training source for the other two serialized estimators was not found in the tracked tree. Preserve all artifacts, Python inference, and training assumptions as the reference. The initial research phase did not add converter packages or run exports.

## 2. Strategy comparison

| Strategy | Advantages | Main risks/costs | Phase 1 assessment |
|---|---|---|---|
| ONNX model export + ONNX Runtime | Standard model interchange; current `sklearn-onnx` support table lists `IsolationForest`, `GradientBoostingRegressor`, `StandardScaler`, and `LinearRegression`; can keep Python as the exporter/reference and run locally without Python in the app. | Conversion support does not prove exact output parity. Preprocessing is not automatically covered. Runtime selection, WebView operator availability, artifact packaging, and Android CPU performance still need real-device testing. ONNX commonly uses float32, while scikit-learn inference can use float64. | **Preferred candidate** for all estimator artifacts, subject to converter, operator, runtime, and differential tests. |
| TypeScript/JavaScript reimplementation | One implementation can run inside the current React UI on both desktop and mobile; no embedded Python; a direct implementation can preserve the existing one-sided decision and explanations. | Reimplementing Isolation Forest path-length scoring, tree traversal, rolling features, pandas date handling, and category/exclusion rules can introduce subtle parity bugs. | Suitable for deterministic feature generation and anomaly decision logic; not the first choice for rewriting all estimator math by hand. |
| Native Rust evaluator | Keeps inference outside the WebView, gives the app a narrow Tauri command boundary, and can package small custom tree/linear evaluators. | Requires a new artifact exporter and custom evaluator; matching scikit-learn's exact scoring, tree threshold, float conversion, and model metadata is engineering work. Android compilation/linking has since been verified for x86_64; ARM64 remains unverified. | Fallback if ONNX conversion/runtime fails, especially for the IsolationForest score path or unsupported operators. |
| Embedded Python/scikit-learn | Reuses the existing implementation with minimal estimator-level rewriting. | Adds a Python runtime, NumPy/Pandas/scikit-learn native dependencies, packaging and ABI complexity, and a large Android compatibility burden. It undermines the simple native app goal and still requires offline dependency bundling. | Not recommended as the initial cross-platform strategy. |

The official ONNX converter support table lists all four estimator/preprocessor classes above. ONNX Runtime Web documents CPU WebAssembly on Windows Chrome/Edge and Android Chrome/Edge. That compatibility table does not explicitly certify Tauri's WebView versions or every required `ai.onnx.ml` operator, so it is a candidate to test—not a verified runtime result.

## 3. Model-specific recommendations

### Model 1 — Isolation Forest plus personalized Modified Z-Score

**Initial candidate (superseded by the implementation in section 6):** Export the global `IsolationForest` estimator to ONNX; implement the category-statistics lookup, personal modified-Z calculation, history eligibility, high-spending guard, status, and explanation as a small typed TypeScript layer. Use a local ONNX Runtime CPU backend only after verifying that it supports the converted model in both Tauri WebViews. Keep a native Rust evaluator as the fallback if score/label parity fails.

Why this split:

- The personal baseline and product decision are explicit application logic, not the Isolation Forest itself. They can be tested independently from the estimator.
- Isolation Forest's learned tree ensemble is a supported ONNX converter candidate, but outlier scoring, class labels, and thresholds must be compared against the exact Python `predict`/decision path, not assumed equivalent.
- Preserve `category_stats.pkl` as the reference; if it is exported to a portable format later, include schema/version/hash metadata and compare category means/deviations or other current statistics exactly.
- Test especially near both decision boundaries. A negative personal modified-Z score cannot become a high-spending anomaly, and the global estimator must not override the validated high-spending guard.

### Model 2 — Next-day Gradient Boosting Regressor

**Initial recommendation (superseded by section 7):** Export `GradientBoostingRegressor` to ONNX and run it using the same offline ONNX Runtime CPU backend. Port the 15-feature builder to deterministic TypeScript; do not attempt to convert the pandas feature-generation code as if it were part of the estimator.

Parity-sensitive details include chronological sorting, duplicate-date aggregation, zero-filled missing days, target-date cutoff, lag/rolling-window shifts, weekday numbering, and `day_number`. Preserve the 28-day-lag insufficient-history behavior and the synthetic-data caveat. The ONNX conversion must use the exact saved estimator and feature order; it must not retrain.

### Model 3 — Seven-day cash-flow model

**Recommendation:** Export the existing `Pipeline(StandardScaler, LinearRegression)` to ONNX and run it in the same local runtime. Port Model 3's transaction cleaning and 36-feature generation to TypeScript only after fixtures capture the current Python output.

Parity-sensitive details include user/date ordering, category aliases, income and transfer handling, credit-card bill-repayment exclusion, missing category behavior, daily aggregation, rolling windows, forecast cutoff, clipping negative forecasts to zero, and status selection for limited history. Retain the source metadata and all experimental/synthetic warnings.

### Initial shared runtime candidate

The original proposal was to prototype **ONNX Runtime Web with CPU/WebAssembly**, bundled with the app and using no CDN. This shared-runtime proposal remains unimplemented; Model 1 now uses the native Rust evaluator described in section 6. The proposal keeps inference in the same React-side data flow for Windows and Android, but actual graph operators would still need verification in both WebViews before using it for Models 2 or 3.

Do not enable GPU/WebGPU as a requirement for future model ports. CPU-only behavior is easier to reproduce and sufficient to assess the relatively small tabular models. No ONNX runtime package is installed in this repository.

## 4. Remaining conversion and parity work

The initial research phase did not perform a conversion. Model 1 and Model 2
have since been ported as described in sections 6 and 7. Remaining portability
work should:

1. For each remaining model, add a separate, reproducible exporter (not a training script) that loads the exact existing artifact, records relevant tool versions, exports to a new offline-only location, and never overwrites `.pkl` or `.joblib` files. Model 1's exporter is described in section 6.
2. Run ONNX checker/shape validation and list the model's required operators and input/output types.
3. Generate deterministic synthetic fixtures by calling the current Python inference functions. Fixtures should include expected features, outputs, statuses, explanation fields, and model metadata; do not include personal transaction data.
4. Compare Python and target-runtime results on Windows and Android using the same fixtures. Classification/status outcomes and branch selection must match exactly. Choose numerical tolerances from observed converter/runtime error and test values at/around each threshold; do not select a convenient tolerance before measuring.
5. For remaining models, test their feature-specific edge cases. Model 1 already covers low/ordinary/high spending, 9-versus-10 history, zero/low variation, and category handling in the Android Rust tests.
6. For each packaged model path, test with networking disabled, verify all required model resources are bundled locally, and confirm no model fetch or transaction transmission occurs. Models 2 and 3 have x86_64 emulator no-network checks documented in sections 7 and 9.
7. Keep existing Python tests and artifacts as the reference suite. A portable implementation is not accepted merely because its output looks plausible.

Performance, model-size, memory, and actual target parity remain unmeasured. Current model metrics derive from synthetic data and do not become more valid through conversion or offline execution.

## 5. Initial Phase 1 recommendation

**Initial recommendation:** pursue ONNX exports for the three learned estimators, TypeScript for their feature/preprocessing and ExpenseML-specific anomaly decisions, and an offline CPU runtime as the shared candidate. Fall back to a Rust evaluator/native ONNX runtime if the WebView operator or parity tests fail.

**Initial outcome:** research only. No conversion was performed in that phase; see section 6 for the subsequent Model 1 implementation.

## 6. Model 1 local Android implementation

The Android offline app now runs the existing Model 1 anomaly analysis through a
native Rust scorer. The original `ml/anomaly_model.pkl` and
`ml/category_stats.pkl` files were not changed or retrained.

- `ml/export_offline_anomaly_model.py` exports the checked-in IsolationForest
  trees, category statistics, and model metadata to
  `frontend/src-tauri/resources/anomaly_model_v1.json`. The export is
  versioned and refuses to overwrite an existing export unless explicitly
  requested.
- `frontend/src-tauri/src/offline_anomaly.rs` loads that bundled JSON, runs the
  forest, applies the existing personal modified-Z calculation and its
  10-expense threshold, and returns a structured result to the local UI. The
  local transaction repository supplies only same-category expense history
  through the native command boundary. No model or transaction data is fetched
  from a server for Android analysis.
- A parity defect found on-device was corrected: scikit-learn counts the root
  node in each path length, so the Rust scorer now adds the leaf depth as node
  count rather than edge count.

**Verified reference result:** the Android ML Insights screen analyzed
₹1,500 in Food and displayed **Anomaly**, score `-0.0424`, category average
`₹303.11`, and Z-score `10.38`. The exact Python reference values are
`-0.042354079970890024`, `303.10791366906477`, and `10.37812921682013`.
The Python reference script also ran successfully with the selected project
interpreter.

**Validation:** all 17 Android Rust unit tests passed on the x86_64 emulator,
including global-score parity, personal-history behavior, CRUD, migration,
wrong-key rejection, and persistence after reopening. The frontend production
build and `npx tauri android build --debug --target x86_64 --apk` both passed.
The installed app completed the local anomaly-analysis UI flow with airplane
mode enabled and no active default network. The APK produced was
`frontend/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`
(317,612,809 bytes).

Model 2's next-day Gradient Boosting implementation is documented in section 7.
Model 3's seven-day implementation is documented in section 9.
Physical-device validation and ARM64 builds remain unverified/blocked as
described in the Android prototype report; this implementation does not claim
full ML feature parity.

## 7. Model 2 local Android implementation

The Android app now runs the existing next-day `GradientBoostingRegressor`
locally. The checked-in Python estimator and feature-generation artifacts were
read-only references; no model was retrained or replaced.

- `ml/export_offline_forecast_model.py` exports the saved estimator to
  `frontend/src-tauri/resources/forecast_model_v1.json` and creates
  deterministic Python reference fixtures in
  `frontend/src-tauri/resources/forecast_reference_v1.json`.
- `frontend/src-tauri/src/offline_forecast.rs` reproduces the 15 ordered input
  features, zero-filled calendar dates, shifted lags and rolling means, and the
  prediction-date cutoff, then evaluates the exported trees in native Rust.
  The feature date is the day before prediction; `day_number` is elapsed days
  from the first available date. Insufficient history and invalid inputs return
  explicit non-prediction outcomes.
- The Android repository reads daily expense totals from the encrypted
  SQLCipher database using integer paise, includes all expense categories, and
  excludes income, transfers, and dates after the forecast cutoff. React calls
  the local Tauri command on Android; the browser continues using its existing
  API path.
- Dashboard and ML Insights show the local forecast, loading/error/insufficient
  history states, and a warning when the most recent 28 daily totals are zero.
  The model's positive output for all-zero history is preserved rather than
  silently changed.

**Parity and tests:** 18 Python-generated scenarios cover zero, constant,
rising, spiky and sparse histories; missing and duplicate dates; cutoff and
minimum-history boundaries; leap day; out-of-range day number; and randomized
histories. Android Rust comparisons use a measured tolerance of
`0.00001` rupees. The x86_64 Android Rust test binary passed **22 tests, 0
failures**. The Python forecast test suite passed **4 tests**. The frontend
production build passed.

**Installed-app check:** the x86_64 debug APK built successfully
(`318,909,929` bytes) and was installed without clearing app data. After
force-stop/relaunch with Wi-Fi disabled, Android reported
`Active default network: none`; the app displayed the persisted local
transaction and opened ML Insights. With the available one-date history, the
forecast correctly displayed **Insufficient Data** and `1 / 29 days`. Model 3
is now implemented and was separately verified by Rust/Python parity fixtures
and the offline emulator build. The shell's
airplane-mode broadcast is permission-denied, so this is verified as a
no-network/Wi-Fi-disabled run, not as a successful system airplane-mode toggle.

The zero-spend warning is important because the original model returns a
positive estimate for all-zero history (Python reference: approximately
₹668.7028365). The trained data is synthetic, so conversion and numerical
parity do not establish real-world forecasting accuracy. Physical-device and
ARM64 validation remain unverified.

## 8. References

## 9. Model 3 local Android implementation

The Android app now runs the existing seven-day expense forecast locally. The
checked-in `cashflow_forecaster.joblib` artifact was loaded read-only and
exported into a versioned JSON document; no retraining or artifact replacement
occurred.

- The original estimator is a scikit-learn
  `Pipeline(StandardScaler, LinearRegression)` with 36 ordered features and a
  seven-day horizon.
- `ml/export_offline_cashflow_model.py` exports the scaler means/scales,
  linear coefficients/intercept, residual quantiles, and feature order.
- `frontend/src-tauri/src/offline_cashflow.rs` reproduces cleaning, category
  aliases, credit-card repayment exclusion, complete-calendar daily
  aggregation, lag/rolling/category/income/calendar feature generation, and
  the learned/baseline insufficient-history branches.
- `frontend/src-tauri/src/android_database.rs` supplies only app-private
  SQLCipher transaction rows through the native command boundary. The Android
  UI calls `local_cashflow_forecast`; no Python, backend, model fetch, or
  internet call is used for inference.
- Dashboard and ML Insights render the result, baseline, insufficient-data,
  loading, error, typical-range and warning states using the existing
  ExpenseML design language.

**Original behavior:** fewer than 7 daily rows are `insufficient_data`; 7–27
rows use average-daily-spending × 7 as `baseline_only`; 28+ rows run the
learned pipeline. The model is explicitly synthetic and experimental.

**Parity:** 12 deterministic Python-generated fixture scenarios cover no data,
short and baseline histories, constant, rising, decreasing, sparse, high
spending, zero spending, limited, and long histories. The Rust fixture
tolerance is `0.01` rupees. The Android Rust binary passed **24 tests**
including Model 3 Python-fixture parity and existing Model 1/Model 2
regression tests.

**Validation:** Python `test_model3_integration.py` plus
`test_forecasting_model.py` passed **11 tests**. The frontend production build
passed. The x86_64 debug APK (320,317,121 bytes) built and installed with
existing app data preserved. It launched with Wi-Fi disabled and
`Active default network: none`; Dashboard and ML Insights opened locally.
The emulator shell was restored to airplane mode off and Wi-Fi on.
The airplane-mode broadcast itself remained permission-denied, so no successful
system airplane-mode toggle is claimed.

Physical-device, ARM64, and real-world-accuracy validation remain blocked or
not performed. The synthetic training caveat remains visible in both UI and
documentation.

- [sklearn-onnx supported scikit-learn models](https://onnx.ai/sklearn-onnx/supported.html)
- [ONNX Runtime Web setup and browser/runtime support table](https://onnxruntime.ai/docs/get-started/with-javascript/web.html)
- [ONNX Runtime execution providers](https://onnxruntime.ai/docs/execution-providers/)
- Project reference: `ml/anomaly_model.py`, `ml/forecasting_model.py`, `ml/model3/predictor.py`, and `ml/model3/models/model_metadata.json`

## 10. Phase 4 offline transaction management

Android expense and income operations continue to use the app-private
SQLCipher transaction repository. Schema version 3 adds a nullable
`request_id` and a unique partial index, with a transactional migration from
version 2. A create retry with the same UUID and payload returns the original
row; reusing that UUID with a different payload is rejected. This is
idempotency for retries, not a rule forbidding legitimate transactions with
matching descriptions or amounts.

Create and update validate ISO calendar dates, positive amounts (stored as
integer paise), transaction types, category/account relationships, and bounded
text fields. Each write and its readback are in one database transaction.
Updates retain the existing row ID and recompute expense anomaly metadata
without counting that row as its own history. Deletion removes the row from
subsequent local reads and forecasts. Model parameters and original Python
artifacts were not changed.

The Android Dashboard now obtains totals from the full local database rather
than the 500-row display page. Expense, income, transfers, month/year
boundaries, category totals, and the 30-day trend are aggregated consistently;
transfers are excluded from expense and income totals. Models 1, 2, and 3
continue to query the current encrypted local transactions, so edits and
deletions affect subsequent inference. The Kotlin bridge also accepts the
existing Model 3 `cashflow_forecast` operation.

Transaction History can export all local rows as UTF-8 CSV with a header and
12 fields: ID, date, name, amount, category, account, destination account,
type, note, anomaly status/score, and creation time. Fields containing commas,
quotes, or line breaks are escaped. Android writes the CSV to app-private
cache and opens the Sharesheet using a temporary read-only FileProvider grant;
it does not export the database or encryption key. Expired cache exports are
removed on a later export. Import was not added because safe import needs
explicit duplicate, validation, and all-or-nothing recovery semantics.

**Validation:** the Android x86_64 Rust suite passed **28 tests**, including
CRUD, schema-v1/v2 migration, idempotency, edit/delete effects on ML data,
validation, aggregation, CSV content/quoting, and Model 1/2/3 regressions.
Python Model 1/2/3 regression tests passed **27 tests** with the existing
Python 3.14 environment (245 SQLAlchemy `datetime.utcnow()` deprecation
warnings). The frontend production build passed. The Android Gradle unit
suite passed **3 tests**.

The x86_64 debug APK rebuilt successfully at
`frontend/src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`
(320,993,281 bytes) and was installed using `adb install -r`, preserving the
existing app data. With Wi-Fi disabled and `Active default network: none`, the
emulator UI added a ₹42.50 expense, edited it to a ₹46.75 income, verified the
separate Dashboard totals, deleted it, and opened the CSV Sharesheet.
ML Insights loaded offline and showed the expected insufficient-history states
for Models 2 and 3. A separate ₹5.67 record remained after force-stop and
relaunch, then was deleted; the pre-existing fictional `Offline smoke test`
row remains. The emulator was restored to airplane mode off and Wi-Fi on
(`Active default network: 103`). No app data was cleared.

Physical-device and ARM64 validation remain unverified. Export has no import
or in-app recovery flow, and cached CSV files are cleaned only during a later
export or by Android cache management.

## Phase 5 — ARM64 validation, APK size, and release readiness

This section supersedes the earlier ARM64 status above. The Rust ARM64
(`aarch64-linux-android`) build succeeded with NDK 30.0.16248370. ABI-specific
Gradle debug APKs were assembled using the already-built, symbol-stripped JNI
libraries: x86_64 is **40,429,721 bytes** and ARM64 is **40,523,364 bytes**.
Both APKs passed `zipalign -c -v 4` and `apksigner verify` (APK Signature
Scheme v2). The build outputs were preserved at
`D:\ExpenseML-phase5-stripped\optimized-x86_64-debug.apk` and
`D:\ExpenseML-phase5-stripped\optimized-arm64-debug.apk`. The baseline APK is
preserved alongside them.

The baseline x86_64 APK was **320,993,281 bytes**. Its native library was
160,207,840 bytes and the archive also contained about 152.4 MB of zero-filled
alignment padding. `llvm-strip --strip-debug` reduced the staged x86_64 and
ARM64 libraries to **33,162,768** and **33,256,408 bytes** respectively;
`llvm-readelf` showed no `.debug_*` sections. The regenerated x86_64 APK is
280,563,560 bytes smaller (about **87.4%**). Model resources remain under
0.8 MB; no model, accuracy, encryption, or app functionality was removed.
The debug `keepDebugSymbols` rules were removed from the generated Android
Gradle configuration.

There was no physical Android device attached; `adb` exposed only the
x86_64 emulator. Its boot completed and the network was left enabled. The
Android Rust test binary ran on that emulator: **28 passed**, including
SQLCipher/key-failure cases, transaction CRUD/migrations, and Model 1/2/3
regressions. Python regressions passed **31 tests** (247 existing SQLAlchemy
`datetime.utcnow()` deprecation warnings), the frontend production build
passed, and the Android Gradle JVM suite had previously passed **3 tests**.
No new physical-device or UI validation is claimed.

The app wraps its random 32-byte SQLCipher key with a non-exportable
Android-Keystore AES-256-GCM key. Existing emulator evidence reports
`KeyInfo: software`, not hardware-backed protection. The manifest disables
backup and the backup/extraction rules exclude app data; the Android manifest
still requests `INTERNET`. Debug cleartext is enabled while the release
placeholder defaults to false. Missing/unwrappable keys fail closed; app
reboot, physical hardware, and uninstall/reinstall lifecycle behavior were not
tested in this phase because those checks are unavailable or risk data loss.

Release packaging remains **unverified**. The release build attempt failed
because the E: volume ran out of space while Gradle merged native libraries
and compiled resources/Kotlin; no release APK or release signature was
produced. The current Gradle file has release optimization/ProGuard
configuration but no explicit release signing configuration; the effective
R8/minification behavior was not verified. The full Tauri packaging pipeline
was not used for the successful ABI-specific debug APKs, so this is not
physical-device or release qualification.
