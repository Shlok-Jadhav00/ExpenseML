# ExpenseML Offline-First Architecture Audit

**Scope:** Phase 0 read-only audit and proposed implementation roadmap
**Audit date:** 2026-11-18

## Executive summary

ExpenseML is currently a React/Vite website backed by a FastAPI service, SQLAlchemy database, server-side user accounts, and Python ML inference. The website can use a locally configured SQLite database during development, but its application flow still depends on the backend, authenticated sessions, and API calls. It is not currently an offline application.

The least disruptive direction is to keep the existing hosted beta as a separate, working target and build an offline Windows/Android target around the existing React UI. The offline target needs its own local data-access layer, persistent local database, account-free startup flow, and portable model inference. A native wrapper such as Tauri is a possible fit, but the project currently has no Tauri/Rust application or native database layer. The mobile database-encryption and ML-portability choices should be proven with small prototypes before feature implementation.

This audit makes no source-code or configuration changes. It does not import, migrate, inspect, or modify transaction records, databases, or model artifacts.

## Current architecture verified

### Frontend and application features

- The frontend is React with Vite and `react-router-dom`; `frontend/package.json` has web build/dev/preview scripts but no native application framework or native-storage dependency.
- `frontend/src/lib/api.js` is the centralized client. It makes same-origin relative API requests by default, includes cookies, and attaches a cached CSRF token to mutations. `VITE_API_BASE_URL` can override the base URL.
- `frontend/src/lib/AuthContext.jsx` restores a backend session and exposes registration, login, logout, consent, and account-deletion actions. Route guards require authentication and a privacy-notice acknowledgment.
- Current pages include a dashboard, add-transaction form, transaction history and deletion, ML insights/sandbox, login, registration, privacy notice, and account settings. The UI includes expense, income, and transfer entry; category charts; anomaly badges; a next-day forecast; and a seven-day cash-flow forecast.
- Transaction history supports filtering, pagination, summary charts, and deletion. No transaction-edit endpoint or user-facing data export/import flow was found.
- `frontend/src/App.jsx` uses browser routes. `vercel.json` sends API requests to Render before its SPA fallback; that configuration is for the hosted website and is not an offline data layer.
- The local, untracked `ExpenseML_DESIGN_SYSTEM.md` describes the existing dark Emerald Tech visual system. Preserve it and follow it for future UI work.

### Backend and data

- `backend/main.py` owns authentication, transaction APIs, anomaly analysis, and both forecasts. It also creates/checks the database schema during application startup.
- `backend/database.py` uses SQLite at `data/expenses.db` by default in development and supports PostgreSQL configuration for production. The production Render/Neon settings remain separate from any future offline target.
- `backend/models.py` stores transaction dates, names, amounts, categories, accounts, type, notes, anomaly results, and ownership. `User` and `UserSession` represent the existing web-account model. Transaction ownership is nullable for compatibility with legacy rows.
- Transaction listing, summary, lookup, deletion, anomaly history, and forecasts filter by the authenticated user. `/analyze` and transaction creation both call the shared anomaly function.
- Relevant API groups include `/auth/*`, `/transactions`, `/transactions/category-summary`, `/analyze`, `/forecast`, `/cashflow-forecast`, and `/health`.
- No cloud-to-device migration or backup/import mechanism is implemented. Account deletion is a server operation against that account's transactions and sessions; it does not define local-device data deletion semantics.

### ML inference and artifacts

I loaded the checked-in inference artifacts read-only to verify their runtime types:

| Model | Loaded implementation | Inference contract and limits |
|---|---|---|
| Anomaly detection | `IsolationForest` plus a personal modified-Z-score path | Uses category statistics and the one-sided high-spending rules in `ml/anomaly_model.py`. The personal baseline becomes eligible after 10 usable same-category expenses. Both the estimator and `category_stats.pkl` are required for the global fallback. |
| Next-day expense forecast | `GradientBoostingRegressor` | `ml/forecasting_model.py` builds 15 ordered daily/history/calendar features. It requires sufficient history for the 28-day lag and explicitly describes the model as trained on synthetic spending data. |
| Seven-day cash-flow forecast | scikit-learn `Pipeline` (`StandardScaler` then `LinearRegression`) | `ml/model3/predictor.py` builds 36 features, forecasts seven days, and requires at least 28 days of history for a learned forecast. `model_metadata.json` identifies the training data as synthetic (38 synthetic users, 9,605 examples) and reports test R² of about 0.146; those results are not evidence of real-world accuracy. |

`notebooks/01_Anomaly_Detection.ipynb` contains Isolation Forest experiments and saves the anomaly artifacts. The tracked project does not include a training notebook/script for the next-day Gradient Boosting artifact or the Model 3 artifact; inference code and Model 3 metadata are present. Keep the existing `.pkl`/`.joblib` files and training assumptions unchanged during the offline transition unless a separate, approved model change is made.

### Tests, packaging, and deployment

The existing test files cover anomaly behavior, authentication and per-user isolation, PostgreSQL/deployment configuration, transaction types and additive schema behavior, and both forecast models:

- `test_model.py`, `test_personalized_anomaly.py`
- `test_auth_isolation.py`, `test_deployment_config.py`
- `test_transaction_types.py`
- `test_forecasting_model.py`, `test_model3_integration.py`

These are backend/web tests; they do not prove offline startup, native database security, platform packaging, or model parity outside Python. The repository has Render/Vercel configuration, but no tracked Tauri/Rust application, Android project, Windows installer configuration, or offline-storage implementation.

## Main design implications and risks

1. **Removing network use is an architectural change.** The current pages obtain and mutate data through `api.js`; setting a different API URL or changing SQLite configuration alone would still leave authentication and API dependencies.
2. **The web account model should not be deleted to make the offline app account-free.** Keep the cloud beta and its accounts intact. The offline target should have a distinct startup/data path, with no registration or login requirement. Define whether a device has one local profile or supports multiple profiles; use a device-local owner/profile key if isolation between local profiles is required.
3. **Financial data needs a local privacy design.** SQLite by itself is not encrypted. Before selecting a native database, decide how a database key is protected with Windows DPAPI / Android Keystore (or an equivalent vetted platform integration), what happens on device backup/restore, and how local account deletion behaves. App-private storage and device-level encryption are useful but should not be represented as application-level database encryption.
4. **The Python artifacts cannot simply be loaded by React or Android.** An embedded Python runtime is a separate packaging/runtime decision and creates a significant Android compatibility burden. A portable implementation or exported model representation is likely needed; it must be compared against the current Python implementation before replacing it.
5. **Inference parity involves more than estimator weights.** Preserve feature order, missing-day handling, date cutoffs, category mapping, transfer/income exclusions, credit-card repayment handling, thresholds, explanations, and insufficient-history behavior. This is especially important for Model 3's pandas feature generation and Model 1's global/personal transition.
6. **Synthetic-model caveats must remain visible.** Keep the existing experimental labels and caveats. Do not claim improved accuracy because data is stored locally or because transaction counts rise.
7. **Research consent must not imply automatic upload.** An offline app can keep all records on-device. If a future user chooses to send an issue or research data, provide a separate explicit action, explain exactly what leaves the device, and let users inspect/redact the payload. Do not silently synchronize transactions or retrain global models.
8. **Web-beta records need an explicit migration policy.** There is no existing export/import flow. Do not copy Neon or local SQLite records automatically. If migration is later requested, design a user-initiated, documented export/import format with validation, preview, duplicate handling, and tests before importing anything.
9. **Backups and deletion need realistic guarantees.** A user-controlled encrypted export and verified restore flow is preferable to an unannounced sync. Explain that deleting a SQLite row does not guarantee forensic erasure from flash storage, journals, or backups.
10. **Protect the existing working tree and hosted deployment.** At audit time, `VERIFICATION_GUIDE.md` already has an unstaged one-character change (a trailing comma in its install command); `AGENT_INSTRUCTIONS.txt`, `PROJECT_CONTEXT.txt`, and `ExpenseML_DESIGN_SYSTEM.md` are untracked local files. Preserve all of them. The existing SQLite files observed under `data/` were not opened or modified.

## Proposed architecture and file boundaries

### Preserve and reuse

- Keep the cloud-beta backend (`backend/`), Render/Vercel configuration, Neon connection model, account/session behavior, and current database records unchanged while the offline product is developed.
- Reuse the React presentation components, charts, formatters, anomaly badges, and transaction forms where they do not depend on web authentication or network APIs.
- Keep the current Python inference code and model artifacts as the reference implementation and parity oracle. Do not retrain them as part of this transition.

### Add for the offline target

- A native app shell and build configuration (evaluate Tauri 2 for Windows and Android before committing to it).
- A local persistence/repository layer behind a small frontend interface, with versioned, additive migrations and an explicit per-device/per-profile ownership model.
- Native-secured key storage and an encrypted-database approach selected and proven on both target platforms.
- A portable inference layer or versioned model bundle, plus deterministic fixtures generated from the current Python paths.
- User-controlled export/import and backup/restore, with an explicit data format and validation. These are currently absent.
- Offline-specific tests, packaging checks, and platform-specific documentation. Do not make the hosted website depend on native-only APIs.

### Adapt only in the offline target

- Route the transaction, dashboard, summary, and forecast pages through the local repository instead of the remote API.
- Replace or bypass login/register/session route guards for the offline app; retain the existing web auth flow for the hosted beta.
- Replace `AuthContext` only where it is being used as local app/device state, not as a server account.
- Adapt `App.jsx`/entry points and app configuration so offline and hosted builds are explicit, separate targets rather than a silent production behavior switch.
- Keep privacy and research language specific to the offline target. Do not show hosted-database claims in a fully local build, and do not conflate mandatory notice acknowledgment with optional sharing/research consent.
- Use a separate local schema. Avoid adding local-only columns or migrations to the cloud database schema unless a separately approved shared requirement justifies it.

The precise file layout should be chosen after the native-storage and inference prototypes. Avoid moving or deleting existing backend and model files merely to make the repository look like a desktop/mobile project.

## Recommended implementation phases

### Phase 1 — Prove platform and data-security choices

- Build a minimal Windows + Android native shell around the existing Vite UI.
- Test database creation, app-private paths, key storage, encryption, app restart, and backup behavior on both platforms.
- Decide one local profile per installation versus multiple profiles; decide supported OS versions and backup/export expectations.
- Keep this as a separate target; do not change the hosted beta or its database.

### Phase 2 — Local data foundation

- Add a versioned local schema and repository operations for create, list, filter, summary, and delete.
- Support expense, income, and transfer records with the same validation semantics as the current application.
- Test database migrations on fresh and populated test databases, persistence after restart, local profile isolation, and deletion. Use only disposable test fixtures.
- Do not point tests at `data/expenses.db` or any production database.

### Phase 3 — Offline model parity

- Implement or package each model behind a local inference interface, in small increments.
- Generate controlled fixtures from current Python code and compare status, scores, explanations, dates, and insufficient-history results within explicitly defined tolerances.
- Include ordinary/low/high expense cases; 9-versus-10 history; date gaps; income/transfers; category normalization; empty and limited history; and Model 3 repayment exclusions.
- Preserve existing experimental warnings and synthetic-data descriptions.

### Phase 4 — Offline UX and explicit data flows

- Connect existing pages to the local repository and provide clear local-only status and empty/error/loading states.
- Remove login and registration only from the offline build; retain hosted-beta routes and behavior.
- Add user-triggered export/import and backup/restore only after their format, encryption, validation, and consent wording are approved.
- Confirm normal use makes no network requests. Any future contact/report flow should be a separate user action with an inspectable payload.

### Phase 5 — Release validation

- Build, install, upgrade, and run on supported Windows and Android versions, including airplane mode.
- Verify data survives restart/update, each local profile can access only its own records, encryption/key-loss behavior is documented, and export/restore works.
- Check that logs, crash reports, analytics, and support payloads do not contain transaction names, amounts, account names, notes, passwords, or keys.
- Run all existing backend tests and frontend build as regression checks; run the new offline/native test suite on each target.

## Acceptance checks before calling it offline-ready

- A clean install opens without an account, backend, Render, Neon, or internet access.
- Users can create, view, filter, summarize, and delete expenses, income, and transfers locally.
- Restarting the app preserves data; local profiles cannot see each other's records if multiple profiles are supported.
- All three models execute locally, or unsupported models are clearly unavailable rather than falling back to a server. Their tested results and explanations match the approved reference behavior.
- Test cases confirm the anomaly model's ordinary/low/high behavior and the forecast models' history and exclusion rules.
- The app produces no transaction-data network traffic during ordinary use.
- Local storage, backup, restore, key-loss, deletion, and data-export behavior are documented and tested on Windows and Android.
- The hosted beta still builds and works independently; no existing database rows or model artifacts were overwritten, imported, or deleted.

## Decisions to resolve before implementation

1. Is one local data profile per device sufficient, or must shared devices support multiple independent profiles?
2. Which minimum Windows and Android versions and distribution channels are required?
3. Should web-beta users be offered a manual export/import path, or should the offline app start with fresh local data only?
4. Must local database encryption be mandatory for the first offline release, and what recovery behavior is acceptable if the OS-protected key is lost?
5. Must all three models ship in the first offline release, or can one forecast remain unavailable until its cross-platform parity is proven?
6. Should optional research remain in the offline release? If yes, what exact, user-reviewed data-sharing flow is permitted?

## Audit verification

- Read the current backend, database models, auth/session code, frontend routes/API client/pages, deployment configuration, model inference code, metadata, and test inventory.
- Loaded model objects read-only to verify the runtime classes reported above.
- No tests/builds were run because this Phase 0 deliverable is an inspection-only audit and importing the backend would invoke startup schema setup against the configured database.
- No source, configuration, local database, transaction record, or model artifact was modified.
