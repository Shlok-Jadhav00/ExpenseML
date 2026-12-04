# Windows encrypted SQLite prototype

This is a disposable Windows-only proof of concept. It is not the production
ExpenseML database and must only be used with fictional sample transactions.
The hosted web beta and its database are not involved.

## What protects the data

- The native Rust layer uses `rusqlite` 0.43 with
  `bundled-sqlcipher-vendored-openssl`. This builds SQLCipher into the
  application instead of relying on whatever SQLite happens to be installed.
  The selected `libsqlite3-sys` 0.40 source pins SQLCipher 4.20.0.
- At first initialization, Rust obtains a 32-byte key from the operating
  system random source. The raw key is only passed to native code and SQLCipher;
  it is not returned to the frontend, read from an environment variable, or
  written to a log or source file.
- Windows DPAPI protects the key for the current Windows user. Only the
  resulting DPAPI-protected blob is written to disk. The database and blob are
  stored under the path returned by Tauri's `app_local_data_dir()` resolver.
- The database key is applied before the first database read. Startup reads
  `PRAGMA cipher_version` and the database schema so a normal, unencrypted
  SQLite build cannot be mistaken for an encrypted one.

The UI displays the cipher version reported by the running native SQLCipher
library. The Rust tests also check that the database has no standard SQLite
plaintext header, that a sample string is not present in the file, and that
the database can be read after reopening it.

## Data and commands

The prototype has one versioned table, `prototype_transactions`, containing
an integer ID, a short description, an amount in paise, a category, and an
automatically generated creation time. The frontend can add, list, update, and
delete fictional sample rows through five narrowly scoped Tauri commands.
Amounts are stored as integer paise rather than floating-point values.

No sample records are seeded automatically. Do not enter real financial
information. This table is separate from all existing web-beta schemas and
transaction records.

## Missing key and recovery behavior

The database and protected-key file are a pair:

- If neither exists, the prototype creates both and initializes a new database.
- If the database exists but the protected key is missing, initialization fails
  and leaves the database bytes unchanged.
- If the key exists but the database is missing, initialization fails rather
  than creating a replacement database.
- If DPAPI cannot unlock the key, or a wrong key is supplied, opening the
  database fails. It is never silently overwritten or re-keyed.

DPAPI normally binds the protected key to the same Windows user and computer.
If the key blob is lost, the user's Windows profile becomes unavailable, or
Windows cannot decrypt it, the encrypted database cannot be recovered from the
database file alone. Preserve or restore the original database and DPAPI blob
together under the same Windows account. This prototype does not implement a
backup or cross-device recovery workflow.

## Build and test on Windows

Install the Rust MSVC toolchain, Visual Studio C++ Build Tools with a Windows
SDK, WebView2, and Strawberry Perl. Perl is required by the vendored OpenSSL
build used by SQLCipher. For example, install Strawberry Perl with:

```powershell
winget install --id StrawberryPerl.StrawberryPerl --exact
```

Ensure Strawberry Perl's `perl\bin` directory is on `PATH`, then run:

```powershell
Set-Location frontend\src-tauri
cargo test

Set-Location ..\..
npm run build
npx tauri dev
```

Tests create disposable files in temporary directories. They cover SQLCipher
version and encrypted-file checks, CRUD, persistence after reopen, wrong-key
failure, missing-key fail-closed behavior, orphaned-key behavior, and a
Windows DPAPI protect/unprotect round trip.

## Research sources

- [rusqlite 0.43.0 release](https://github.com/rusqlite/rusqlite/releases/tag/v0.43.0)
- [rusqlite 0.43.0 feature manifest](https://docs.rs/crate/rusqlite/0.43.0/source/Cargo.toml)
- [SQLCipher keying and `cipher_version` API](https://www.zetetic.net/sqlcipher/sqlcipher-api/)
- [Microsoft `CryptProtectData` documentation](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)
