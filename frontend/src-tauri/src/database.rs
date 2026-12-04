use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    sync::Mutex,
};

use rusqlite::{Connection, OpenFlags, params};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use zeroize::Zeroizing;

const DATABASE_FILE: &str = "prototype-transactions.sqlcipher";
const PROTECTED_KEY_FILE: &str = "prototype-transactions.key.dpapi";
const KEY_LENGTH: usize = 32;
const SCHEMA_VERSION: i64 = 1;
const MAX_DESCRIPTION_LENGTH: usize = 120;
const MAX_CATEGORY_LENGTH: usize = 40;
const MAX_AMOUNT_PAISE: i64 = 100_000_000_000;
const INVALID_TRANSACTION_INPUT: &str =
    "Enter a description and category, plus a positive amount with up to two decimal places.";

type StoreResult<T> = Result<T, &'static str>;

const DATABASE_PAIR_MISSING: &str = "The prototype database and protected key must be restored together. No replacement was created.";
const DATABASE_KEY_MISSING: &str =
    "The protected database key is missing. The existing database was left unchanged.";
const DATABASE_KEY_UNAVAILABLE: &str =
    "The prototype database key could not be unlocked. The existing database was left unchanged.";
const DATABASE_INITIALIZATION_FAILED: &str =
    "The encrypted prototype database could not be initialized.";
const DATABASE_VERSION_UNSUPPORTED: &str = "This prototype database version is not supported.";
const DATABASE_NOT_INITIALIZED: &str =
    "Initialize the local prototype database before using transactions.";
const TRANSACTION_NOT_FOUND: &str = "The requested sample transaction was not found.";

#[derive(Default)]
pub struct DatabaseState {
    database: Mutex<Option<EncryptedDatabase>>,
}

#[derive(Serialize)]
pub struct DatabaseInfo {
    cipher_version: String,
}

#[derive(Serialize)]
pub struct PrototypeTransaction {
    id: i64,
    description: String,
    amount_paise: i64,
    category: String,
    created_at: String,
}

struct EncryptedDatabase {
    connection: Connection,
    cipher_version: String,
}

impl EncryptedDatabase {
    fn open_or_create(data_directory: &Path) -> StoreResult<Self> {
        fs::create_dir_all(data_directory).map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        Self::open_or_create_at(data_directory)
    }

    fn open_or_create_at(data_directory: &Path) -> StoreResult<Self> {
        let database_path = data_directory.join(DATABASE_FILE);
        let protected_key_path = data_directory.join(PROTECTED_KEY_FILE);

        match (database_path.exists(), protected_key_path.exists()) {
            (true, true) => {
                let protected_key =
                    fs::read(&protected_key_path).map_err(|_| DATABASE_KEY_UNAVAILABLE)?;
                let key = key_protection::unprotect(&protected_key)
                    .map_err(|_| DATABASE_KEY_UNAVAILABLE)?;
                Self::open_with_key(&database_path, &key)
            }
            (false, false) => Self::create_new_pair(&database_path, &protected_key_path),
            (true, false) => Err(DATABASE_KEY_MISSING),
            (false, true) => Err(DATABASE_PAIR_MISSING),
        }
    }

    fn create_new_pair(database_path: &Path, protected_key_path: &Path) -> StoreResult<Self> {
        let key = generate_key()?;
        let protected_key =
            key_protection::protect(&key).map_err(|_| DATABASE_INITIALIZATION_FAILED)?;

        let database_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(database_path)
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;

        let mut protected_key_file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(protected_key_path)
        {
            Ok(file) => file,
            Err(_) => {
                drop(database_file);
                remove_created_file(database_path)?;
                return Err(DATABASE_INITIALIZATION_FAILED);
            }
        };

        if protected_key_file
            .write_all(&protected_key)
            .and_then(|()| protected_key_file.sync_all())
            .is_err()
        {
            drop(protected_key_file);
            drop(database_file);
            remove_created_file(protected_key_path)?;
            remove_created_file(database_path)?;
            return Err(DATABASE_INITIALIZATION_FAILED);
        }

        drop(protected_key_file);
        drop(database_file);

        match Self::open_with_key(database_path, &key) {
            Ok(database) => Ok(database),
            Err(error) => {
                remove_created_file(protected_key_path)?;
                remove_created_file(database_path)?;
                Err(error)
            }
        }
    }

    fn open_with_key(database_path: &Path, key: &[u8; KEY_LENGTH]) -> StoreResult<Self> {
        let connection =
            Connection::open_with_flags(database_path, OpenFlags::SQLITE_OPEN_READ_WRITE)
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        apply_encryption_key(&connection, key)?;

        let cipher_version = connection
            .query_row("PRAGMA cipher_version", [], |row| row.get::<_, String>(0))
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        if cipher_version.trim().is_empty() {
            return Err(DATABASE_INITIALIZATION_FAILED);
        }

        connection
            .query_row("SELECT count(*) FROM sqlite_master", [], |row| {
                row.get::<_, i64>(0)
            })
            .map_err(|_| DATABASE_KEY_UNAVAILABLE)?;

        let schema_version = connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        match schema_version {
            0 => {
                let migration = connection
                    .unchecked_transaction()
                    .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
                migration
                    .execute_batch(
                        "CREATE TABLE prototype_transactions (
                            id INTEGER PRIMARY KEY AUTOINCREMENT,
                            description TEXT NOT NULL
                                CHECK(length(trim(description)) BETWEEN 1 AND 120),
                            amount_paise INTEGER NOT NULL
                                CHECK(amount_paise BETWEEN 1 AND 100000000000),
                            category TEXT NOT NULL
                                CHECK(length(trim(category)) BETWEEN 1 AND 40),
                            created_at TEXT NOT NULL
                                DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
                        );
                        CREATE INDEX idx_prototype_transactions_created_at
                            ON prototype_transactions(created_at);",
                    )
                    .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
                migration
                    .pragma_update(None, "user_version", SCHEMA_VERSION)
                    .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
                migration
                    .commit()
                    .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
            }
            SCHEMA_VERSION => {}
            _ => return Err(DATABASE_VERSION_UNSUPPORTED),
        }

        Ok(Self {
            connection,
            cipher_version,
        })
    }

    fn list(&self) -> StoreResult<Vec<PrototypeTransaction>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, description, amount_paise, category, created_at
                 FROM prototype_transactions
                 ORDER BY id DESC",
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;

        let transactions = statement
            .query_map([], |row| {
                Ok(PrototypeTransaction {
                    id: row.get(0)?,
                    description: row.get(1)?,
                    amount_paise: row.get(2)?,
                    category: row.get(3)?,
                    created_at: row.get(4)?,
                })
            })
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;

        Ok(transactions)
    }

    fn add(&self, description: &str, amount_paise: i64, category: &str) -> StoreResult<()> {
        let description = validate_text(description, MAX_DESCRIPTION_LENGTH)?;
        validate_amount(amount_paise)?;
        let category = validate_text(category, MAX_CATEGORY_LENGTH)?;

        self.connection
            .execute(
                "INSERT INTO prototype_transactions (description, amount_paise, category)
                 VALUES (?1, ?2, ?3)",
                params![description, amount_paise, category],
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        Ok(())
    }

    fn update(
        &self,
        id: i64,
        description: &str,
        amount_paise: i64,
        category: &str,
    ) -> StoreResult<()> {
        if id <= 0 {
            return Err(TRANSACTION_NOT_FOUND);
        }
        let description = validate_text(description, MAX_DESCRIPTION_LENGTH)?;
        validate_amount(amount_paise)?;
        let category = validate_text(category, MAX_CATEGORY_LENGTH)?;

        let changed = self
            .connection
            .execute(
                "UPDATE prototype_transactions
                 SET description = ?1, amount_paise = ?2, category = ?3
                 WHERE id = ?4",
                params![description, amount_paise, category, id],
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        if changed == 0 {
            return Err(TRANSACTION_NOT_FOUND);
        }
        Ok(())
    }

    fn delete(&self, id: i64) -> StoreResult<()> {
        if id <= 0 {
            return Err(TRANSACTION_NOT_FOUND);
        }
        let changed = self
            .connection
            .execute("DELETE FROM prototype_transactions WHERE id = ?1", [id])
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        if changed == 0 {
            return Err(TRANSACTION_NOT_FOUND);
        }
        Ok(())
    }
}

#[tauri::command]
pub fn initialize_prototype_database(
    app: AppHandle,
    state: State<'_, DatabaseState>,
) -> Result<DatabaseInfo, String> {
    let mut database = state
        .database
        .lock()
        .map_err(|_| DATABASE_INITIALIZATION_FAILED.to_string())?;
    if database.is_none() {
        let data_directory = app
            .path()
            .app_local_data_dir()
            .map_err(|_| DATABASE_INITIALIZATION_FAILED.to_string())?;
        *database =
            Some(EncryptedDatabase::open_or_create(&data_directory).map_err(str::to_string)?);
    }

    let database = database
        .as_ref()
        .ok_or_else(|| DATABASE_INITIALIZATION_FAILED.to_string())?;
    Ok(DatabaseInfo {
        cipher_version: database.cipher_version.clone(),
    })
}

#[tauri::command]
pub fn list_prototype_transactions(
    state: State<'_, DatabaseState>,
) -> Result<Vec<PrototypeTransaction>, String> {
    with_database(&state, EncryptedDatabase::list)
}

#[tauri::command]
pub fn add_prototype_transaction(
    state: State<'_, DatabaseState>,
    description: String,
    amount_paise: i64,
    category: String,
) -> Result<(), String> {
    with_database(&state, |database| {
        database.add(&description, amount_paise, &category)
    })
}

#[tauri::command]
pub fn update_prototype_transaction(
    state: State<'_, DatabaseState>,
    id: i64,
    description: String,
    amount_paise: i64,
    category: String,
) -> Result<(), String> {
    with_database(&state, |database| {
        database.update(id, &description, amount_paise, &category)
    })
}

#[tauri::command]
pub fn delete_prototype_transaction(
    state: State<'_, DatabaseState>,
    id: i64,
) -> Result<(), String> {
    with_database(&state, |database| database.delete(id))
}

fn with_database<T>(
    state: &State<'_, DatabaseState>,
    operation: impl FnOnce(&EncryptedDatabase) -> StoreResult<T>,
) -> Result<T, String> {
    let database = state
        .database
        .lock()
        .map_err(|_| DATABASE_INITIALIZATION_FAILED.to_string())?;
    operation(database.as_ref().ok_or(DATABASE_NOT_INITIALIZED)?).map_err(str::to_string)
}

fn apply_encryption_key(connection: &Connection, key: &[u8; KEY_LENGTH]) -> StoreResult<()> {
    let mut key_hex = Zeroizing::new(String::with_capacity(KEY_LENGTH * 2));
    for byte in key {
        use std::fmt::Write;
        write!(&mut *key_hex, "{byte:02x}").map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
    }

    let key_pragma = Zeroizing::new(format!("PRAGMA key = \"x'{}'\";", key_hex.as_str()));
    connection
        .execute_batch(key_pragma.as_str())
        .map_err(|_| DATABASE_INITIALIZATION_FAILED)
}

fn generate_key() -> StoreResult<Zeroizing<[u8; KEY_LENGTH]>> {
    let mut key = Zeroizing::new([0_u8; KEY_LENGTH]);
    getrandom::fill(&mut *key).map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
    Ok(key)
}

fn validate_text(value: &str, maximum_length: usize) -> StoreResult<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > maximum_length {
        return Err(INVALID_TRANSACTION_INPUT);
    }
    Ok(value.to_owned())
}

fn validate_amount(amount_paise: i64) -> StoreResult<()> {
    if !(1..=MAX_AMOUNT_PAISE).contains(&amount_paise) {
        return Err(INVALID_TRANSACTION_INPUT);
    }
    Ok(())
}

fn remove_created_file(path: &Path) -> StoreResult<()> {
    fs::remove_file(path).map_err(|_| DATABASE_PAIR_MISSING)
}

#[cfg(windows)]
mod key_protection {
    use std::{ptr, slice};

    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    use zeroize::{Zeroize, Zeroizing};

    use super::{KEY_LENGTH, StoreResult};

    struct LocalAllocation(*mut u8);

    impl Drop for LocalAllocation {
        fn drop(&mut self) {
            unsafe {
                LocalFree(self.0.cast());
            }
        }
    }

    pub(super) fn protect(key: &[u8; KEY_LENGTH]) -> StoreResult<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: KEY_LENGTH as u32,
            pbData: key.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        let succeeded = unsafe {
            CryptProtectData(
                &input,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if succeeded == 0 {
            return Err(super::DATABASE_INITIALIZATION_FAILED);
        }

        let allocation = LocalAllocation(output.pbData);
        if output.pbData.is_null() || output.cbData == 0 {
            return Err(super::DATABASE_INITIALIZATION_FAILED);
        }
        let protected = unsafe { slice::from_raw_parts(output.pbData, output.cbData as usize) };
        let _keep_allocation_alive = allocation;
        Ok(protected.to_vec())
    }

    pub(super) fn unprotect(protected_key: &[u8]) -> StoreResult<Zeroizing<[u8; KEY_LENGTH]>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(protected_key.len())
                .map_err(|_| super::DATABASE_KEY_UNAVAILABLE)?,
            pbData: protected_key.as_ptr().cast_mut(),
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        let succeeded = unsafe {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if succeeded == 0 {
            return Err(super::DATABASE_KEY_UNAVAILABLE);
        }

        let allocation = LocalAllocation(output.pbData);
        if output.pbData.is_null() || output.cbData as usize != KEY_LENGTH {
            return Err(super::DATABASE_KEY_UNAVAILABLE);
        }
        let plaintext = unsafe { slice::from_raw_parts(output.pbData, output.cbData as usize) };
        let mut key = Zeroizing::new([0_u8; KEY_LENGTH]);
        key.copy_from_slice(plaintext);
        unsafe {
            slice::from_raw_parts_mut(output.pbData, output.cbData as usize).zeroize();
        }
        let _keep_allocation_alive = allocation;
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use tempfile::tempdir;
    use zeroize::Zeroizing;

    use super::{
        DATABASE_FILE, DATABASE_KEY_MISSING, DATABASE_PAIR_MISSING, EncryptedDatabase, KEY_LENGTH,
        PROTECTED_KEY_FILE,
    };

    fn open_test_database(directory: &Path) -> EncryptedDatabase {
        EncryptedDatabase::open_or_create_at(directory)
            .expect("temporary encrypted database should initialize")
    }

    #[test]
    fn creates_sqlcipher_database_and_supports_crud() {
        let directory = tempdir().expect("temporary directory should be available");
        let database = open_test_database(directory.path());

        assert!(database.cipher_version.starts_with("4."));
        database
            .add("Prototype coffee", 5_000, "Food")
            .expect("sample transaction should be added");
        let listed = database.list().expect("sample should be listed");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].description, "Prototype coffee");
        assert_eq!(listed[0].amount_paise, 5_000);
        assert_eq!(listed[0].category, "Food");

        database
            .update(listed[0].id, "Prototype tea", 2_500, "Food")
            .expect("sample transaction should be updated");
        let updated = database.list().expect("updated sample should be listed");
        assert_eq!(updated[0].description, "Prototype tea");
        assert_eq!(updated[0].amount_paise, 2_500);

        database
            .delete(updated[0].id)
            .expect("sample transaction should be deleted");
        assert!(database.list().expect("list should succeed").is_empty());

        let database_bytes =
            fs::read(directory.path().join(DATABASE_FILE)).expect("database should exist");
        assert!(!database_bytes.starts_with(b"SQLite format 3\0"));
        assert!(
            !database_bytes
                .windows(b"Prototype tea".len())
                .any(|window| window == b"Prototype tea")
        );
    }

    #[test]
    fn transactions_persist_after_reopening_the_database() {
        let directory = tempdir().expect("temporary directory should be available");
        {
            let database = open_test_database(directory.path());
            database
                .add("Restart sample", 12_345, "Transport")
                .expect("sample transaction should be added");
        }

        let reopened = open_test_database(directory.path());
        let transactions = reopened.list().expect("sample should persist");
        assert_eq!(transactions.len(), 1);
        assert_eq!(transactions[0].description, "Restart sample");
        assert_eq!(transactions[0].amount_paise, 12_345);
    }

    #[test]
    fn wrong_key_cannot_open_or_change_the_existing_database() {
        let directory = tempdir().expect("temporary directory should be available");
        let database = open_test_database(directory.path());
        database
            .add("Wrong key sample", 9_900, "Other")
            .expect("sample transaction should be added");
        drop(database);

        let database_path = directory.path().join(DATABASE_FILE);
        let before = fs::read(&database_path).expect("database should exist");
        let wrong_key = Zeroizing::new([0xA5_u8; KEY_LENGTH]);

        assert!(EncryptedDatabase::open_with_key(&database_path, &wrong_key).is_err());
        assert_eq!(
            fs::read(&database_path).expect("database should remain readable as bytes"),
            before
        );
    }

    #[test]
    fn missing_key_fails_closed_without_replacing_database_or_key() {
        let directory = tempdir().expect("temporary directory should be available");
        let database = open_test_database(directory.path());
        database
            .add("Missing key sample", 1_000, "Other")
            .expect("sample transaction should be added");
        drop(database);

        let database_path = directory.path().join(DATABASE_FILE);
        let protected_key_path = directory.path().join(PROTECTED_KEY_FILE);
        let before = fs::read(&database_path).expect("database should exist");
        fs::remove_file(&protected_key_path).expect("test key should be removed");

        assert_eq!(
            EncryptedDatabase::open_or_create_at(directory.path()).err(),
            Some(DATABASE_KEY_MISSING)
        );
        assert_eq!(
            fs::read(&database_path).expect("database should not be replaced"),
            before
        );
        assert!(!protected_key_path.exists());
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_protects_and_restores_the_random_key_for_the_current_user() {
        let original = Zeroizing::new([0x3C_u8; KEY_LENGTH]);
        let protected = super::key_protection::protect(&original)
            .expect("Windows DPAPI should protect the key");
        let restored = super::key_protection::unprotect(&protected)
            .expect("the current Windows user should restore the key");

        assert_eq!(*restored, *original);
    }

    #[test]
    fn orphaned_protected_key_does_not_create_a_replacement_database() {
        let directory = tempdir().expect("temporary directory should be available");
        let database = open_test_database(directory.path());
        drop(database);

        let database_path = directory.path().join(DATABASE_FILE);
        let protected_key_path = directory.path().join(PROTECTED_KEY_FILE);
        fs::remove_file(&database_path).expect("test database should be removed");

        assert_eq!(
            EncryptedDatabase::open_or_create_at(directory.path()).err(),
            Some(DATABASE_PAIR_MISSING)
        );
        assert!(protected_key_path.exists());
        assert!(!database_path.exists());
    }
}
