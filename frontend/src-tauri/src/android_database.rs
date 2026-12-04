use std::{
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
};

use crate::offline_anomaly::{self, ExpenseAnalysis};
use crate::offline_cashflow::{self, CashflowForecastResult, CashflowTransaction};
use crate::offline_forecast::{self, ForecastResult};
use jni::{
    JNIEnv,
    objects::{JByteArray, JObject, JString},
    sys::jstring,
};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, params, params_from_iter, types::Value as SqlValue,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use tauri::{
    AppHandle, Manager, Runtime, State,
    plugin::{Builder, PluginHandle, TauriPlugin},
};
use zeroize::{Zeroize, Zeroizing};

const DATABASE_FILE: &str = "prototype-transactions.sqlcipher";
const KEY_FILE: &str = "prototype-transactions.key.android-keystore";
const KEY_LENGTH: usize = 32;
const SCHEMA_VERSION: i64 = 3;
const PROTOTYPE_SCHEMA_VERSION: i64 = 1;
const TRANSACTION_SCHEMA_VERSION: i64 = 2;
const MAX_DESCRIPTION_LENGTH: usize = 120;
const MAX_CATEGORY_LENGTH: usize = 40;
const MAX_NOTE_LENGTH: usize = 500;
const MAX_AMOUNT_PAISE: i64 = 100_000_000_000;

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
const INVALID_TRANSACTION_INPUT: &str = "Enter a valid date, type, name, amount, and account; categorize expenses and income, and use distinct transfer accounts.";

type StoreResult<T> = Result<T, &'static str>;

pub struct AndroidDatabasePlugin<R: Runtime>(PluginHandle<R>);

pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("android-database")
        .setup(|app, api| {
            let handle =
                api.register_android_plugin("com.expenseml.app", "AndroidDatabaseKeyPlugin")?;
            app.manage(AndroidDatabasePlugin(handle));
            Ok(())
        })
        .build()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PluginRequest {
    database_directory: String,
    request_json: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MailtoRequest {
    mailto_url: String,
}

#[derive(Deserialize)]
struct PluginReply {
    result: Option<Value>,
    error: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
enum DatabaseRequest {
    Initialize {
        #[serde(default)]
        database_creation_authorized: bool,
    },
    List,
    Add {
        description: String,
        amount_paise: i64,
        category: String,
    },
    Update {
        id: i64,
        description: String,
        amount_paise: i64,
        category: String,
    },
    Delete {
        id: i64,
    },
    CreateTransaction {
        transaction: LocalTransactionInput,
        #[serde(default)]
        request_id: Option<String>,
    },
    UpdateTransaction {
        id: i64,
        transaction: LocalTransactionInput,
    },
    AnalyzeExpense {
        amount_paise: i64,
        category: String,
        as_of_date: String,
    },
    ListTransactions {
        #[serde(default)]
        categories: Option<Vec<String>>,
        #[serde(default)]
        category: Option<String>,
        #[serde(default, rename = "type")]
        transaction_type: Option<String>,
        #[serde(default)]
        account: Option<String>,
        #[serde(default)]
        search: Option<String>,
        #[serde(default = "default_transaction_limit")]
        limit: i64,
        #[serde(default)]
        offset: i64,
    },
    CategorySummary,
    DeleteTransaction {
        id: i64,
    },
    Forecast {
        prediction_date: String,
        as_of_date: String,
    },
    CashflowForecast {
        forecast_date: String,
    },
    DashboardSummary {
        as_of_date: String,
    },
    ExportTransactions,
}

fn default_transaction_limit() -> i64 {
    50
}

#[derive(Deserialize, Serialize)]
pub struct LocalTransactionInput {
    date: String,
    name: String,
    amount: f64,
    category: Option<String>,
    account: String,
    to_account: Option<String>,
    #[serde(rename = "type")]
    transaction_type: String,
    note: Option<String>,
}

struct ValidatedLocalTransaction {
    date: String,
    name: String,
    amount_paise: i64,
    category: String,
    account: String,
    to_account: Option<String>,
    transaction_type: String,
    note: Option<String>,
}

#[derive(Deserialize, Serialize)]
pub struct LocalTransaction {
    id: i64,
    date: String,
    name: String,
    amount: f64,
    category: String,
    account: String,
    to_account: Option<String>,
    #[serde(rename = "type")]
    transaction_type: String,
    note: Option<String>,
    anomaly_status: Option<String>,
    anomaly_score: Option<f64>,
    created_at: String,
}

#[derive(Deserialize, Serialize)]
pub struct LocalTransactionList {
    count: i64,
    transactions: Vec<LocalTransaction>,
}

#[derive(Deserialize, Serialize)]
pub struct LocalCategorySummaryItem {
    name: String,
    value: f64,
    count: i64,
    percentage: f64,
}

#[derive(Deserialize, Serialize)]
pub struct LocalCategorySummary {
    total_expense: f64,
    categories: Vec<LocalCategorySummaryItem>,
}

#[derive(Deserialize, Serialize)]
pub struct LocalDailyExpense {
    date: String,
    amount: f64,
}

#[derive(Deserialize, Serialize)]
pub struct LocalDashboardSummary {
    total_count: i64,
    total_expenses: f64,
    total_income: f64,
    monthly_expenses: f64,
    monthly_income: f64,
    anomaly_count: i64,
    categories: Vec<LocalCategorySummaryItem>,
    trend_data: Vec<LocalDailyExpense>,
}

#[derive(Deserialize, Serialize)]
pub struct DatabaseInfo {
    cipher_version: String,
    keystore_security_level: String,
}

#[derive(Deserialize, Serialize)]
pub struct PrototypeTransaction {
    id: i64,
    description: String,
    amount_paise: i64,
    category: String,
    created_at: String,
}

#[derive(Deserialize, Serialize)]
struct NativeReply {
    result: Value,
    error: Option<String>,
}

struct EncryptedDatabase {
    connection: Connection,
    cipher_version: String,
}

impl EncryptedDatabase {
    fn initialize(directory: &Path, key: &[u8; KEY_LENGTH]) -> StoreResult<Self> {
        fs::create_dir_all(directory).map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        let path = directory.join(DATABASE_FILE);
        if !path.exists() {
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => drop(file),
                Err(_) if path.exists() => {}
                Err(_) => return Err(DATABASE_INITIALIZATION_FAILED),
            }
        }
        Self::open_with_key(&path, key)
    }

    fn open_with_key(path: &Path, key: &[u8; KEY_LENGTH]) -> StoreResult<Self> {
        let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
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
                    .pragma_update(None, "user_version", PROTOTYPE_SCHEMA_VERSION)
                    .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
                migration
                    .commit()
                    .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
            }
            1 | TRANSACTION_SCHEMA_VERSION => {}
            SCHEMA_VERSION => {}
            _ => return Err(DATABASE_VERSION_UNSUPPORTED),
        }

        let schema_version = connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        if schema_version == 1 {
            let migration = connection
                .unchecked_transaction()
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
            migration
                .execute_batch(
                    "CREATE TABLE transactions (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        date TEXT NOT NULL
                            CHECK(length(date) = 10),
                        name TEXT NOT NULL
                            CHECK(length(trim(name)) > 0),
                        amount_paise INTEGER NOT NULL
                            CHECK(amount_paise > 0),
                        category TEXT NOT NULL
                            CHECK(length(trim(category)) > 0),
                        account TEXT NOT NULL
                            CHECK(length(trim(account)) > 0),
                        to_account TEXT,
                        type TEXT NOT NULL
                            CHECK(type IN ('expense', 'income', 'transfer')),
                        note TEXT,
                        anomaly_status TEXT,
                        anomaly_score REAL,
                        created_at TEXT NOT NULL
                            DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                        CHECK(
                            (type = 'transfer'
                                AND length(trim(to_account)) > 0
                                AND account != to_account
                                AND category = 'Transfer')
                            OR
                            (type IN ('expense', 'income') AND to_account IS NULL)
                        )
                    );
                    CREATE INDEX idx_transactions_date
                        ON transactions(date DESC, id DESC);
                    CREATE INDEX idx_transactions_category
                        ON transactions(category);
                    CREATE INDEX idx_transactions_account
                        ON transactions(account);
                    CREATE INDEX idx_transactions_type
                        ON transactions(type);",
                )
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
            migration
                .pragma_update(None, "user_version", TRANSACTION_SCHEMA_VERSION)
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
            migration
                .commit()
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        }

        let schema_version = connection
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        if schema_version == TRANSACTION_SCHEMA_VERSION {
            let migration = connection
                .unchecked_transaction()
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
            migration
                .execute_batch(
                    "ALTER TABLE transactions ADD COLUMN request_id TEXT;
                    CREATE UNIQUE INDEX idx_transactions_request_id
                        ON transactions(request_id)
                        WHERE request_id IS NOT NULL;",
                )
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
            migration
                .pragma_update(None, "user_version", SCHEMA_VERSION)
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
            migration
                .commit()
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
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

        statement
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
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)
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

    #[cfg(test)]
    fn create_transaction(&self, input: &LocalTransactionInput) -> StoreResult<LocalTransaction> {
        self.create_transaction_with_idempotency(input, None)
    }

    fn create_transaction_with_idempotency(
        &self,
        input: &LocalTransactionInput,
        request_id: Option<&str>,
    ) -> StoreResult<LocalTransaction> {
        let transaction = validate_local_transaction(input)?;
        let request_id = request_id.map(validate_request_id).transpose()?;
        if let Some(request_id) = request_id {
            let existing = self
                .connection
                .query_row(
                    "SELECT id, date, name, amount_paise, category, account,
                            to_account, type, note, anomaly_status, anomaly_score, created_at
                     FROM transactions WHERE request_id = ?1",
                    [request_id],
                    local_transaction_from_row,
                )
                .optional()
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
            if let Some(existing) = existing {
                if same_transaction(&existing, &transaction) {
                    return Ok(existing);
                }
                return Err(INVALID_TRANSACTION_INPUT);
            }
        }
        let (anomaly_status, anomaly_score) = self.transaction_analysis(&transaction, None)?;

        let database_transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        database_transaction
            .execute(
                "INSERT INTO transactions
                    (date, name, amount_paise, category, account, to_account, type, note,
                     anomaly_status, anomaly_score, request_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    transaction.date,
                    transaction.name,
                    transaction.amount_paise,
                    transaction.category,
                    transaction.account,
                    transaction.to_account,
                    transaction.transaction_type,
                    transaction.note,
                    anomaly_status,
                    anomaly_score,
                    request_id,
                ],
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        let id = database_transaction.last_insert_rowid();
        let created = database_transaction
            .query_row(
                "SELECT id, date, name, amount_paise, category, account,
                        to_account, type, note, anomaly_status, anomaly_score, created_at
                 FROM transactions WHERE id = ?1",
                [id],
                local_transaction_from_row,
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        database_transaction
            .commit()
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        Ok(created)
    }

    fn update_transaction(
        &self,
        id: i64,
        input: &LocalTransactionInput,
    ) -> StoreResult<LocalTransaction> {
        if id <= 0 {
            return Err(TRANSACTION_NOT_FOUND);
        }
        let transaction = validate_local_transaction(input)?;
        let (anomaly_status, anomaly_score) = self.transaction_analysis(&transaction, Some(id))?;
        let database_transaction = self
            .connection
            .unchecked_transaction()
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        let changed = database_transaction
            .execute(
                "UPDATE transactions
                 SET date = ?1, name = ?2, amount_paise = ?3, category = ?4,
                     account = ?5, to_account = ?6, type = ?7, note = ?8,
                     anomaly_status = ?9, anomaly_score = ?10
                 WHERE id = ?11",
                params![
                    transaction.date,
                    transaction.name,
                    transaction.amount_paise,
                    transaction.category,
                    transaction.account,
                    transaction.to_account,
                    transaction.transaction_type,
                    transaction.note,
                    anomaly_status,
                    anomaly_score,
                    id
                ],
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        if changed == 0 {
            return Err(TRANSACTION_NOT_FOUND);
        }
        let updated = database_transaction
            .query_row(
                "SELECT id, date, name, amount_paise, category, account,
                        to_account, type, note, anomaly_status, anomaly_score, created_at
                 FROM transactions WHERE id = ?1",
                [id],
                local_transaction_from_row,
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        database_transaction
            .commit()
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        Ok(updated)
    }

    fn analyze_expense(
        &self,
        amount_paise: i64,
        category: &str,
        as_of_date: &str,
    ) -> StoreResult<ExpenseAnalysis> {
        validate_amount(amount_paise)?;
        validate_bounded_local_text(category, MAX_CATEGORY_LENGTH)?;
        validate_date(as_of_date)?;
        let historical_amounts = self.historical_amounts(category, as_of_date, None)?;
        offline_anomaly::analyze_expense(amount_paise as f64 / 100.0, category, &historical_amounts)
            .map_err(|_| offline_anomaly::MODEL_UNAVAILABLE)
    }

    fn transaction_analysis(
        &self,
        transaction: &ValidatedLocalTransaction,
        exclude_id: Option<i64>,
    ) -> StoreResult<(Option<String>, Option<f64>)> {
        if transaction.transaction_type != "expense" {
            return Ok((Some("Not Applicable".to_owned()), None));
        }
        let historical_amounts =
            self.historical_amounts(&transaction.category, &transaction.date, exclude_id)?;
        let result = offline_anomaly::analyze_expense(
            transaction.amount_paise as f64 / 100.0,
            &transaction.category,
            &historical_amounts,
        )
        .map_err(|_| offline_anomaly::MODEL_UNAVAILABLE)?;
        Ok((Some(result.status), result.anomaly_score))
    }

    fn historical_amounts(
        &self,
        category: &str,
        as_of_date: &str,
        exclude_id: Option<i64>,
    ) -> StoreResult<Vec<f64>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT amount_paise FROM transactions
                 WHERE type = 'expense' AND category = ?1 AND date <= ?2
                   AND (?3 IS NULL OR id != ?3)
                 ORDER BY date, id",
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        statement
            .query_map(params![category, as_of_date, exclude_id], |row| {
                row.get::<_, i64>(0).map(|amount| amount as f64 / 100.0)
            })
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)
    }

    fn list_transactions(
        &self,
        categories: Option<&[String]>,
        category: Option<&str>,
        transaction_type: Option<&str>,
        account: Option<&str>,
        search: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> StoreResult<LocalTransactionList> {
        if !(1..=500).contains(&limit) || offset < 0 {
            return Err(INVALID_TRANSACTION_INPUT);
        }

        let mut clauses = Vec::new();
        let mut values = Vec::<SqlValue>::new();
        if let Some(categories) = categories.filter(|items| !items.is_empty()) {
            let placeholders = std::iter::repeat_n("?", categories.len())
                .collect::<Vec<_>>()
                .join(", ");
            clauses.push(format!("category IN ({placeholders})"));
            values.extend(categories.iter().cloned().map(SqlValue::Text));
        } else if let Some(category) = category {
            clauses.push("category = ?".to_owned());
            values.push(SqlValue::Text(category.to_owned()));
        }
        if let Some(transaction_type) = transaction_type {
            clauses.push("type = ?".to_owned());
            values.push(SqlValue::Text(transaction_type.to_owned()));
        }
        if let Some(account) = account {
            clauses.push("account = ?".to_owned());
            values.push(SqlValue::Text(account.to_owned()));
        }
        if let Some(search) = search.map(str::trim).filter(|value| !value.is_empty()) {
            if search.chars().count() > 100 {
                return Err(INVALID_TRANSACTION_INPUT);
            }
            clauses.push(
                "instr(lower(name || ' ' || category || ' ' || account || ' ' ||
                    COALESCE(to_account, '') || ' ' || COALESCE(note, '')), lower(?)) > 0"
                    .to_owned(),
            );
            values.push(SqlValue::Text(search.to_owned()));
        }
        let where_clause = if clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", clauses.join(" AND "))
        };
        let count = self
            .connection
            .query_row(
                &format!("SELECT COUNT(*) FROM transactions{where_clause}"),
                params_from_iter(values.iter()),
                |row| row.get(0),
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        values.push(SqlValue::Integer(limit));
        values.push(SqlValue::Integer(offset));

        let mut statement = self
            .connection
            .prepare(&format!(
                "SELECT id, date, name, amount_paise, category, account,
                        to_account, type, note, anomaly_status, anomaly_score, created_at
                 FROM transactions{where_clause}
                 ORDER BY date DESC, id DESC
                 LIMIT ? OFFSET ?"
            ))
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        let transactions = statement
            .query_map(params_from_iter(values.iter()), local_transaction_from_row)
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;

        Ok(LocalTransactionList {
            count,
            transactions,
        })
    }

    fn category_summary(&self) -> StoreResult<LocalCategorySummary> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT category, TOTAL(amount_paise), COUNT(*)
                 FROM transactions
                 WHERE type = 'expense'
                 GROUP BY category
                 ORDER BY TOTAL(amount_paise) DESC",
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, f64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        let total_paise = rows.iter().map(|(_, amount, _)| amount).sum::<f64>();
        let categories = rows
            .into_iter()
            .map(|(name, amount_paise, count)| LocalCategorySummaryItem {
                name,
                value: round_to_two_decimals(amount_paise / 100.0),
                count,
                percentage: if total_paise > 0.0 {
                    round_to_one_decimal(amount_paise / total_paise * 100.0)
                } else {
                    0.0
                },
            })
            .collect();
        Ok(LocalCategorySummary {
            total_expense: round_to_two_decimals(total_paise / 100.0),
            categories,
        })
    }

    fn dashboard_summary(&self, as_of_date: &str) -> StoreResult<LocalDashboardSummary> {
        validate_date(as_of_date)?;
        let (
            total_count,
            total_expenses,
            total_income,
            monthly_expenses,
            monthly_income,
            anomaly_count,
        ) = self
            .connection
            .query_row(
                "SELECT COUNT(*),
                            TOTAL(CASE WHEN type = 'expense' THEN amount_paise ELSE 0 END),
                            TOTAL(CASE WHEN type = 'income' THEN amount_paise ELSE 0 END),
                            TOTAL(CASE WHEN type = 'expense'
                                AND substr(date, 1, 7) = substr(?1, 1, 7)
                                THEN amount_paise ELSE 0 END),
                            TOTAL(CASE WHEN type = 'income'
                                AND substr(date, 1, 7) = substr(?1, 1, 7)
                                THEN amount_paise ELSE 0 END),
                            COUNT(CASE WHEN type = 'expense'
                                AND anomaly_status = 'Anomaly' THEN 1 END)
                     FROM transactions",
                [as_of_date],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, f64>(1)?,
                        row.get::<_, f64>(2)?,
                        row.get::<_, f64>(3)?,
                        row.get::<_, f64>(4)?,
                        row.get::<_, i64>(5)?,
                    ))
                },
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        let mut statement = self
            .connection
            .prepare(
                "SELECT date, TOTAL(amount_paise)
                 FROM transactions
                 WHERE type = 'expense'
                   AND date BETWEEN date(?1, '-29 days') AND ?1
                 GROUP BY date
                 ORDER BY date",
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        let trend_data = statement
            .query_map([as_of_date], |row| {
                Ok(LocalDailyExpense {
                    date: row.get(0)?,
                    amount: round_to_two_decimals(row.get::<_, f64>(1)? / 100.0),
                })
            })
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        let categories = self.category_summary()?.categories;

        Ok(LocalDashboardSummary {
            total_count,
            total_expenses: round_to_two_decimals(total_expenses / 100.0),
            total_income: round_to_two_decimals(total_income / 100.0),
            monthly_expenses: round_to_two_decimals(monthly_expenses / 100.0),
            monthly_income: round_to_two_decimals(monthly_income / 100.0),
            anomaly_count,
            categories,
            trend_data,
        })
    }

    fn export_transactions_csv(&self) -> StoreResult<String> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT id, date, name, amount_paise, category, account,
                        to_account, type, note, anomaly_status, anomaly_score, created_at
                 FROM transactions ORDER BY date, id",
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        let transactions = statement
            .query_map([], local_transaction_from_row)
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        if transactions.is_empty() {
            return Err("There are no local transactions to export.");
        }

        let mut csv = String::from(
            "id,date,name,amount,category,account,to_account,type,note,anomaly_status,anomaly_score,created_at\r\n",
        );
        for transaction in transactions {
            let fields = [
                transaction.id.to_string(),
                transaction.date,
                transaction.name,
                format!("{:.2}", transaction.amount),
                transaction.category,
                transaction.account,
                transaction.to_account.unwrap_or_default(),
                transaction.transaction_type,
                transaction.note.unwrap_or_default(),
                transaction.anomaly_status.unwrap_or_default(),
                transaction
                    .anomaly_score
                    .map(|score| score.to_string())
                    .unwrap_or_default(),
                transaction.created_at,
            ];
            for (index, field) in fields.iter().enumerate() {
                if index > 0 {
                    csv.push(',');
                }
                push_csv_field(&mut csv, field);
            }
            csv.push_str("\r\n");
        }
        Ok(csv)
    }

    fn daily_expense_totals(&self, feature_date: &str) -> StoreResult<Vec<(String, f64)>> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT date, SUM(amount_paise)
                 FROM transactions
                 WHERE type = 'expense' AND date <= ?1
                 GROUP BY date
                 ORDER BY date",
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        statement
            .query_map([feature_date], |row| {
                let amount_paise = row.get::<_, i64>(1)?;
                Ok((row.get::<_, String>(0)?, amount_paise as f64 / 100.0))
            })
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)
    }

    fn forecast(&self, prediction_date: &str, as_of_date: &str) -> StoreResult<ForecastResult> {
        let feature_date = offline_forecast::feature_date_for_prediction(prediction_date)?;
        let daily_totals = self.daily_expense_totals(&feature_date)?;
        offline_forecast::predict(&daily_totals, prediction_date, as_of_date)
    }

    fn cashflow_forecast(&self, forecast_date: &str) -> StoreResult<CashflowForecastResult> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT date, name, amount_paise, category, type, note
                 FROM transactions
                 WHERE date <= ?1
                 ORDER BY date, id",
            )
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        let transactions = statement
            .query_map([forecast_date], |row| {
                Ok(CashflowTransaction {
                    date: row.get(0)?,
                    name: row.get(1)?,
                    amount_paise: row.get(2)?,
                    category: row.get(3)?,
                    transaction_type: row.get(4)?,
                    note: row.get(5)?,
                })
            })
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        offline_cashflow::predict(&transactions, forecast_date)
    }

    fn delete_transaction(&self, id: i64) -> StoreResult<()> {
        if id <= 0 {
            return Err(TRANSACTION_NOT_FOUND);
        }
        let changed = self
            .connection
            .execute("DELETE FROM transactions WHERE id = ?1", [id])
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
        if changed == 0 {
            return Err(TRANSACTION_NOT_FOUND);
        }
        Ok(())
    }
}

fn local_transaction_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LocalTransaction> {
    let amount_paise: i64 = row.get(3)?;
    Ok(LocalTransaction {
        id: row.get(0)?,
        date: row.get(1)?,
        name: row.get(2)?,
        amount: amount_paise as f64 / 100.0,
        category: row.get(4)?,
        account: row.get(5)?,
        to_account: row.get(6)?,
        transaction_type: row.get(7)?,
        note: row.get(8)?,
        anomaly_status: row.get(9)?,
        anomaly_score: row.get(10)?,
        created_at: row.get(11)?,
    })
}

#[tauri::command]
pub async fn initialize_prototype_database(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
) -> Result<DatabaseInfo, String> {
    dispatch(
        &app,
        &plugin,
        DatabaseRequest::Initialize {
            database_creation_authorized: false,
        },
    )
    .await
}

#[tauri::command]
pub async fn local_dashboard_summary(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
    as_of_date: String,
) -> Result<LocalDashboardSummary, String> {
    dispatch(
        &app,
        &plugin,
        DatabaseRequest::DashboardSummary { as_of_date },
    )
    .await
}

#[tauri::command]
pub async fn export_local_transactions_csv(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
) -> Result<String, String> {
    dispatch(&app, &plugin, DatabaseRequest::ExportTransactions).await
}

#[tauri::command]
pub async fn open_mailto_draft(
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
    mailto_url: String,
) -> Result<(), String> {
    plugin
        .0
        .run_mobile_plugin_async::<Value>("openMailtoDraft", MailtoRequest { mailto_url })
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_prototype_transactions(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
) -> Result<Vec<PrototypeTransaction>, String> {
    dispatch(&app, &plugin, DatabaseRequest::List).await
}

#[tauri::command]
pub async fn add_prototype_transaction(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
    description: String,
    amount_paise: i64,
    category: String,
) -> Result<(), String> {
    dispatch(
        &app,
        &plugin,
        DatabaseRequest::Add {
            description,
            amount_paise,
            category,
        },
    )
    .await
}

#[tauri::command]
pub async fn update_prototype_transaction(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
    id: i64,
    description: String,
    amount_paise: i64,
    category: String,
) -> Result<(), String> {
    dispatch(
        &app,
        &plugin,
        DatabaseRequest::Update {
            id,
            description,
            amount_paise,
            category,
        },
    )
    .await
}

#[tauri::command]
pub async fn delete_prototype_transaction(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
    id: i64,
) -> Result<(), String> {
    dispatch(&app, &plugin, DatabaseRequest::Delete { id }).await
}

#[tauri::command]
pub async fn create_local_transaction(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
    transaction: LocalTransactionInput,
    request_id: String,
) -> Result<LocalTransaction, String> {
    dispatch(
        &app,
        &plugin,
        DatabaseRequest::CreateTransaction {
            transaction,
            request_id: Some(request_id),
        },
    )
    .await
}

#[tauri::command]
pub async fn update_local_transaction(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
    id: i64,
    transaction: LocalTransactionInput,
) -> Result<LocalTransaction, String> {
    dispatch(
        &app,
        &plugin,
        DatabaseRequest::UpdateTransaction { id, transaction },
    )
    .await
}

#[tauri::command]
pub async fn analyze_local_expense(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
    amount: f64,
    category: String,
    as_of_date: String,
) -> Result<ExpenseAnalysis, String> {
    let amount_paise = amount_to_paise(amount).map_err(str::to_owned)?;
    dispatch(
        &app,
        &plugin,
        DatabaseRequest::AnalyzeExpense {
            amount_paise,
            category,
            as_of_date,
        },
    )
    .await
}

#[tauri::command]
pub async fn list_local_transactions(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
    categories: Option<Vec<String>>,
    category: Option<String>,
    transaction_type: Option<String>,
    account: Option<String>,
    search: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> Result<LocalTransactionList, String> {
    dispatch(
        &app,
        &plugin,
        DatabaseRequest::ListTransactions {
            categories,
            category,
            transaction_type,
            account,
            search,
            limit: limit.unwrap_or_else(default_transaction_limit),
            offset: offset.unwrap_or_default(),
        },
    )
    .await
}

#[tauri::command]
pub async fn local_category_summary(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
) -> Result<LocalCategorySummary, String> {
    dispatch(&app, &plugin, DatabaseRequest::CategorySummary).await
}

#[tauri::command]
pub async fn delete_local_transaction(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
    id: i64,
) -> Result<(), String> {
    dispatch(&app, &plugin, DatabaseRequest::DeleteTransaction { id }).await
}

#[tauri::command]
pub async fn local_expense_forecast(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
    prediction_date: String,
    as_of_date: String,
) -> Result<ForecastResult, String> {
    dispatch(
        &app,
        &plugin,
        DatabaseRequest::Forecast {
            prediction_date,
            as_of_date,
        },
    )
    .await
}

#[tauri::command]
pub async fn local_cashflow_forecast(
    app: AppHandle,
    plugin: State<'_, AndroidDatabasePlugin<tauri::Wry>>,
    forecast_date: String,
) -> Result<CashflowForecastResult, String> {
    dispatch(
        &app,
        &plugin,
        DatabaseRequest::CashflowForecast { forecast_date },
    )
    .await
}

async fn dispatch<T: DeserializeOwned>(
    app: &AppHandle,
    plugin: &AndroidDatabasePlugin<tauri::Wry>,
    request: DatabaseRequest,
) -> Result<T, String> {
    let directory = app
        .path()
        .app_local_data_dir()
        .map_err(|_| DATABASE_INITIALIZATION_FAILED.to_string())?;
    let plugin_request = PluginRequest {
        database_directory: directory.to_string_lossy().into_owned(),
        request_json: serde_json::to_string(&request)
            .map_err(|_| DATABASE_INITIALIZATION_FAILED.to_string())?,
    };
    let reply: PluginReply = plugin
        .0
        .run_mobile_plugin_async("executeDatabaseRequest", plugin_request)
        .await
        .map_err(|_| DATABASE_INITIALIZATION_FAILED.to_string())?;
    if let Some(error) = reply.error {
        return Err(error);
    }
    serde_json::from_value(reply.result.unwrap_or(Value::Null))
        .map_err(|_| DATABASE_INITIALIZATION_FAILED.to_string())
}

fn execute_request(
    request_json: &str,
    directory: &Path,
    key: &[u8; KEY_LENGTH],
) -> StoreResult<Value> {
    let request: DatabaseRequest =
        serde_json::from_str(request_json).map_err(|_| DATABASE_INITIALIZATION_FAILED)?;
    let database_path = directory.join(DATABASE_FILE);
    let protected_key_path = directory.join(KEY_FILE);

    if let DatabaseRequest::Initialize {
        database_creation_authorized,
    } = &request
    {
        if database_path.exists() && !protected_key_path.exists() {
            return Err(DATABASE_KEY_MISSING);
        }
        if !protected_key_path.exists() {
            return Err(DATABASE_INITIALIZATION_FAILED);
        }
        if !database_path.exists() && !database_creation_authorized {
            return Err(DATABASE_PAIR_MISSING);
        }
        let database = EncryptedDatabase::initialize(directory, key)?;
        return serde_json::to_value(DatabaseInfo {
            cipher_version: database.cipher_version,
            keystore_security_level: String::new(),
        })
        .map_err(|_| DATABASE_INITIALIZATION_FAILED);
    }

    if !database_path.exists() {
        return Err(if protected_key_path.exists() {
            DATABASE_PAIR_MISSING
        } else {
            DATABASE_NOT_INITIALIZED
        });
    }
    if !protected_key_path.exists() {
        return Err(DATABASE_KEY_MISSING);
    }
    let database = EncryptedDatabase::open_with_key(&database_path, key)?;
    match request {
        DatabaseRequest::Initialize { .. } => unreachable!(),
        DatabaseRequest::List => {
            serde_json::to_value(database.list()?).map_err(|_| DATABASE_INITIALIZATION_FAILED)
        }
        DatabaseRequest::Add {
            description,
            amount_paise,
            category,
        } => {
            database.add(&description, amount_paise, &category)?;
            Ok(Value::Null)
        }
        DatabaseRequest::Update {
            id,
            description,
            amount_paise,
            category,
        } => {
            database.update(id, &description, amount_paise, &category)?;
            Ok(Value::Null)
        }
        DatabaseRequest::Delete { id } => {
            database.delete(id)?;
            Ok(Value::Null)
        }
        DatabaseRequest::CreateTransaction {
            transaction,
            request_id,
        } => serde_json::to_value(
            database.create_transaction_with_idempotency(&transaction, request_id.as_deref())?,
        )
        .map_err(|_| DATABASE_INITIALIZATION_FAILED),
        DatabaseRequest::UpdateTransaction { id, transaction } => {
            serde_json::to_value(database.update_transaction(id, &transaction)?)
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)
        }
        DatabaseRequest::AnalyzeExpense {
            amount_paise,
            category,
            as_of_date,
        } => {
            serde_json::to_value(database.analyze_expense(amount_paise, &category, &as_of_date)?)
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)
        }
        DatabaseRequest::ListTransactions {
            categories,
            category,
            transaction_type,
            account,
            search,
            limit,
            offset,
        } => serde_json::to_value(database.list_transactions(
            categories.as_deref(),
            category.as_deref(),
            transaction_type.as_deref(),
            account.as_deref(),
            search.as_deref(),
            limit,
            offset,
        )?)
        .map_err(|_| DATABASE_INITIALIZATION_FAILED),
        DatabaseRequest::CategorySummary => serde_json::to_value(database.category_summary()?)
            .map_err(|_| DATABASE_INITIALIZATION_FAILED),
        DatabaseRequest::DeleteTransaction { id } => {
            database.delete_transaction(id)?;
            Ok(Value::Null)
        }
        DatabaseRequest::Forecast {
            prediction_date,
            as_of_date,
        } => serde_json::to_value(database.forecast(&prediction_date, &as_of_date)?)
            .map_err(|_| DATABASE_INITIALIZATION_FAILED),
        DatabaseRequest::CashflowForecast { forecast_date } => {
            serde_json::to_value(database.cashflow_forecast(&forecast_date)?)
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)
        }
        DatabaseRequest::DashboardSummary { as_of_date } => {
            serde_json::to_value(database.dashboard_summary(&as_of_date)?)
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)
        }
        DatabaseRequest::ExportTransactions => {
            serde_json::to_value(database.export_transactions_csv()?)
                .map_err(|_| DATABASE_INITIALIZATION_FAILED)
        }
    }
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

fn validate_local_text(value: &str) -> StoreResult<String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(INVALID_TRANSACTION_INPUT);
    }
    Ok(value.to_owned())
}

fn validate_bounded_local_text(value: &str, maximum_length: usize) -> StoreResult<String> {
    let value = validate_local_text(value)?;
    if value.chars().count() > maximum_length {
        return Err(INVALID_TRANSACTION_INPUT);
    }
    Ok(value)
}

fn validate_request_id(value: &str) -> StoreResult<&str> {
    let bytes = value.as_bytes();
    if bytes.len() != 36
        || ![8, 13, 18, 23]
            .into_iter()
            .all(|index| bytes[index] == b'-')
        || !bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| matches!(index, 8 | 13 | 18 | 23) || byte.is_ascii_hexdigit())
    {
        return Err(INVALID_TRANSACTION_INPUT);
    }
    Ok(value)
}

fn same_transaction(existing: &LocalTransaction, requested: &ValidatedLocalTransaction) -> bool {
    amount_to_paise(existing.amount).ok() == Some(requested.amount_paise)
        && existing.date == requested.date
        && existing.name == requested.name
        && existing.category == requested.category
        && existing.account == requested.account
        && existing.to_account == requested.to_account
        && existing.transaction_type == requested.transaction_type
        && existing.note == requested.note
}

fn push_csv_field(csv: &mut String, value: &str) {
    if value.contains([',', '"', '\r', '\n']) {
        csv.push('"');
        for character in value.chars() {
            if character == '"' {
                csv.push('"');
            }
            csv.push(character);
        }
        csv.push('"');
    } else {
        csv.push_str(value);
    }
}

fn validate_local_transaction(
    input: &LocalTransactionInput,
) -> StoreResult<ValidatedLocalTransaction> {
    let date = validate_date(&input.date)?.to_owned();
    let name = validate_bounded_local_text(&input.name, MAX_DESCRIPTION_LENGTH)?;
    let amount_paise = amount_to_paise(input.amount)?;
    validate_amount(amount_paise)?;
    let account = validate_bounded_local_text(&input.account, MAX_CATEGORY_LENGTH)?;
    let note = input
        .note
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| validate_bounded_local_text(value, MAX_NOTE_LENGTH))
        .transpose()?;

    let (category, to_account) = match input.transaction_type.as_str() {
        "expense" | "income" => {
            if input.to_account.is_some() {
                return Err(INVALID_TRANSACTION_INPUT);
            }
            let category = input
                .category
                .as_deref()
                .ok_or(INVALID_TRANSACTION_INPUT)
                .and_then(|value| validate_bounded_local_text(value, MAX_CATEGORY_LENGTH))?;
            (category, None)
        }
        "transfer" => {
            if input
                .category
                .as_deref()
                .is_some_and(|value| !value.trim().is_empty())
            {
                return Err(INVALID_TRANSACTION_INPUT);
            }
            let to_account = input
                .to_account
                .as_deref()
                .ok_or(INVALID_TRANSACTION_INPUT)
                .and_then(|value| validate_bounded_local_text(value, MAX_CATEGORY_LENGTH))?;
            if account == to_account {
                return Err(INVALID_TRANSACTION_INPUT);
            }
            ("Transfer".to_owned(), Some(to_account))
        }
        _ => return Err(INVALID_TRANSACTION_INPUT),
    };

    Ok(ValidatedLocalTransaction {
        date,
        name,
        amount_paise,
        category,
        account,
        to_account,
        transaction_type: input.transaction_type.clone(),
        note,
    })
}

fn validate_date(value: &str) -> StoreResult<&str> {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| matches!(index, 4 | 7) || byte.is_ascii_digit())
    {
        return Err(INVALID_TRANSACTION_INPUT);
    }

    let year = value[0..4]
        .parse::<u32>()
        .map_err(|_| INVALID_TRANSACTION_INPUT)?;
    let month = value[5..7]
        .parse::<u32>()
        .map_err(|_| INVALID_TRANSACTION_INPUT)?;
    let day = value[8..10]
        .parse::<u32>()
        .map_err(|_| INVALID_TRANSACTION_INPUT)?;
    if year == 0 {
        return Err(INVALID_TRANSACTION_INPUT);
    }
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 400 == 0 || (year % 4 == 0 && year % 100 != 0) => 29,
        2 => 28,
        _ => return Err(INVALID_TRANSACTION_INPUT),
    };
    if day == 0 || day > days_in_month {
        return Err(INVALID_TRANSACTION_INPUT);
    }
    Ok(value)
}

fn amount_to_paise(amount: f64) -> StoreResult<i64> {
    let scaled = amount * 100.0;
    if !amount.is_finite() || amount <= 0.0 || !scaled.is_finite() || scaled >= i64::MAX as f64 {
        return Err(INVALID_TRANSACTION_INPUT);
    }
    let rounded = scaled.round();
    if (scaled - rounded).abs() > 0.000_001 {
        return Err(INVALID_TRANSACTION_INPUT);
    }
    Ok(rounded as i64)
}

fn round_to_one_decimal(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn round_to_two_decimals(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn encode_native_reply(reply: NativeReply) -> String {
    serde_json::to_string(&reply).unwrap_or_else(|_| {
        format!(
            "{{\"result\":null,\"error\":\"{}\"}}",
            DATABASE_INITIALIZATION_FAILED
        )
    })
}

// Called only by the Android Keystore plugin through JNI, never by the webview.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_expenseml_app_AndroidDatabaseKeyPlugin_nativeDatabaseRequest(
    mut env: JNIEnv,
    _this: JObject,
    request_json: JString,
    database_key: JByteArray,
    database_directory: JString,
) -> jstring {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let request_json = env
            .get_string(&request_json)
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?
            .to_string_lossy()
            .into_owned();
        let directory = env
            .get_string(&database_directory)
            .map_err(|_| DATABASE_INITIALIZATION_FAILED)?
            .to_string_lossy()
            .into_owned();
        let mut bytes = env
            .convert_byte_array(&database_key)
            .map_err(|_| DATABASE_KEY_UNAVAILABLE)?;
        if bytes.len() != KEY_LENGTH {
            bytes.zeroize();
            return Err(DATABASE_KEY_UNAVAILABLE);
        }

        let mut key = Zeroizing::new([0_u8; KEY_LENGTH]);
        key.copy_from_slice(&bytes);
        bytes.zeroize();
        execute_request(&request_json, &PathBuf::from(directory), &key)
    }));

    let reply = match result {
        Ok(Ok(value)) => NativeReply {
            result: value,
            error: None,
        },
        Ok(Err(error)) => NativeReply {
            result: Value::Null,
            error: Some(error.to_string()),
        },
        Err(_) => NativeReply {
            result: Value::Null,
            error: Some(DATABASE_INITIALIZATION_FAILED.to_string()),
        },
    };

    match env.new_string(encode_native_reply(reply)) {
        Ok(value) => value.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path};

    use tempfile::tempdir;
    use zeroize::Zeroizing;

    use super::{
        DATABASE_FILE, DATABASE_KEY_MISSING, DATABASE_KEY_UNAVAILABLE, DATABASE_NOT_INITIALIZED,
        DATABASE_PAIR_MISSING, EncryptedDatabase, KEY_FILE, KEY_LENGTH, LocalTransactionInput,
        amount_to_paise, apply_encryption_key, execute_request,
    };
    use rusqlite::Connection;

    fn test_key(byte: u8) -> Zeroizing<[u8; KEY_LENGTH]> {
        Zeroizing::new([byte; KEY_LENGTH])
    }

    fn initialize(directory: &Path, key: &[u8; KEY_LENGTH]) -> EncryptedDatabase {
        EncryptedDatabase::initialize(directory, key)
            .expect("disposable encrypted database should initialize")
    }

    #[test]
    fn creates_sqlcipher_database_and_supports_crud() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0x3C);
        let database = initialize(directory.path(), &key);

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

        let bytes = fs::read(directory.path().join(DATABASE_FILE)).expect("database should exist");
        assert!(!bytes.starts_with(b"SQLite format 3\0"));
        assert!(
            !bytes
                .windows(b"Prototype tea".len())
                .any(|window| window == b"Prototype tea")
        );
    }

    #[test]
    fn transactions_persist_after_reopening_the_database() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0x51);
        {
            let database = initialize(directory.path(), &key);
            database
                .add("Restart sample", 12_345, "Transport")
                .expect("sample transaction should be added");
        }

        let reopened = initialize(directory.path(), &key);
        let transactions = reopened.list().expect("sample should persist");
        assert_eq!(transactions.len(), 1);
        assert_eq!(transactions[0].description, "Restart sample");
        assert_eq!(transactions[0].amount_paise, 12_345);
    }

    #[test]
    fn wrong_key_is_rejected_without_changing_the_database() {
        let directory = tempdir().expect("temporary directory should be available");
        let original_key = test_key(0x14);
        let database = initialize(directory.path(), &original_key);
        database
            .add("Wrong key sample", 9_900, "Other")
            .expect("sample transaction should be added");
        drop(database);

        let path = directory.path().join(DATABASE_FILE);
        let before = fs::read(&path).expect("database should exist");
        let wrong_key = test_key(0xA5);

        assert_eq!(
            EncryptedDatabase::open_with_key(&path, &wrong_key).err(),
            Some(DATABASE_KEY_UNAVAILABLE)
        );
        assert_eq!(fs::read(path).expect("database should remain"), before);
    }

    #[test]
    fn missing_key_does_not_create_a_replacement_database() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0x23);
        let database = initialize(directory.path(), &key);
        database
            .add("Missing key sample", 1_000, "Other")
            .expect("sample transaction should be added");
        drop(database);

        let path = directory.path().join(DATABASE_FILE);
        let protected_key_path = directory.path().join(KEY_FILE);
        fs::write(&protected_key_path, b"protected test key")
            .expect("disposable protected-key marker should be written");
        let before = fs::read(&path).expect("database should exist");
        fs::remove_file(protected_key_path).expect("disposable key marker should be removed");

        assert_eq!(
            execute_request(r#"{"operation":"initialize"}"#, directory.path(), &key).err(),
            Some(DATABASE_KEY_MISSING)
        );
        assert_eq!(fs::read(path).expect("database should remain"), before);
    }

    #[test]
    fn non_initialization_operations_on_a_fresh_directory_do_not_create_files() {
        let requests = [
            r#"{"operation":"list"}"#,
            r#"{"operation":"add","description":"Sample","amount_paise":100,"category":"Other"}"#,
            r#"{"operation":"update","id":1,"description":"Sample","amount_paise":100,"category":"Other"}"#,
            r#"{"operation":"delete","id":1}"#,
            r#"{"operation":"create_transaction","transaction":{"date":"2026-03-01","name":"Sample","amount":1.0,"category":"Food","account":"Cash","type":"expense"}}"#,
            r#"{"operation":"update_transaction","id":1,"transaction":{"date":"2026-03-01","name":"Sample","amount":1.0,"category":"Food","account":"Cash","type":"expense"}}"#,
            r#"{"operation":"analyze_expense","amount_paise":100,"category":"Food","as_of_date":"2026-03-01"}"#,
            r#"{"operation":"list_transactions","categories":null,"category":null,"type":null,"account":null,"limit":50,"offset":0}"#,
            r#"{"operation":"category_summary"}"#,
            r#"{"operation":"delete_transaction","id":1}"#,
            r#"{"operation":"forecast","prediction_date":"2026-03-02","as_of_date":"2026-03-01"}"#,
            r#"{"operation":"cashflow_forecast","forecast_date":"2026-03-01"}"#,
            r#"{"operation":"dashboard_summary","as_of_date":"2026-03-01"}"#,
            r#"{"operation":"export_transactions"}"#,
        ];

        for request in requests {
            let directory = tempdir().expect("temporary directory should be available");
            let key = test_key(0x71);
            let before = fs::read_dir(directory.path())
                .expect("fresh directory should be readable")
                .map(|entry| {
                    entry
                        .expect("directory entry should be readable")
                        .file_name()
                })
                .collect::<Vec<_>>();

            assert_eq!(
                execute_request(request, directory.path(), &key).err(),
                Some(DATABASE_NOT_INITIALIZED),
                "request was {request}"
            );
            let after = fs::read_dir(directory.path())
                .expect("directory should remain readable")
                .map(|entry| {
                    entry
                        .expect("directory entry should be readable")
                        .file_name()
                })
                .collect::<Vec<_>>();
            assert_eq!(after, before, "request was {request}");
            assert!(!directory.path().join(DATABASE_FILE).exists());
            assert!(!directory.path().join(KEY_FILE).exists());
        }
    }

    #[test]
    fn orphaned_key_is_rejected_without_changing_directory_contents() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0x82);
        let protected_key_path = directory.path().join(KEY_FILE);
        fs::write(&protected_key_path, b"protected test key")
            .expect("disposable protected-key marker should be written");
        let before = fs::read_dir(directory.path())
            .expect("directory should be readable")
            .map(|entry| {
                let path = entry.expect("directory entry should be readable").path();
                let contents = fs::read(&path).expect("test key should be readable");
                (path.file_name().unwrap().to_owned(), contents)
            })
            .collect::<Vec<_>>();

        assert_eq!(
            execute_request(r#"{"operation":"list"}"#, directory.path(), &key).err(),
            Some(DATABASE_PAIR_MISSING)
        );

        let after = fs::read_dir(directory.path())
            .expect("directory should remain readable")
            .map(|entry| {
                let path = entry.expect("directory entry should be readable").path();
                let contents = fs::read(&path).expect("test key should remain readable");
                (path.file_name().unwrap().to_owned(), contents)
            })
            .collect::<Vec<_>>();
        assert_eq!(after, before);
        assert!(!directory.path().join(DATABASE_FILE).exists());
    }

    #[test]
    fn initialization_requires_authorization_to_create_a_missing_database() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0x93);
        fs::write(directory.path().join(KEY_FILE), b"protected test key")
            .expect("disposable protected-key marker should be written");

        assert_eq!(
            execute_request(r#"{"operation":"initialize"}"#, directory.path(), &key).err(),
            Some(DATABASE_PAIR_MISSING)
        );
        assert!(!directory.path().join(DATABASE_FILE).exists());
    }

    #[test]
    fn authorized_first_initialization_creates_the_database() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0xA4);
        fs::write(directory.path().join(KEY_FILE), b"protected test key")
            .expect("disposable protected-key marker should be written");

        execute_request(
            r#"{"operation":"initialize","database_creation_authorized":true}"#,
            directory.path(),
            &key,
        )
        .expect("newly created key should authorize first initialization");
        assert!(directory.path().join(DATABASE_FILE).exists());
    }

    #[test]
    fn forecast_uses_daily_expense_totals_and_excludes_other_types_and_future_rows() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0xB5);
        let database = initialize(directory.path(), &key);

        for day in 1..=29 {
            let date = format!("2025-01-{day:02}");
            let category = if day % 2 == 0 { "Food" } else { "Transport" };
            database
                .connection
                .execute(
                    "INSERT INTO transactions (date, name, amount_paise, category, account, type)
                     VALUES (?1, 'Expense', ?2, ?3, 'Cash', 'expense')",
                    rusqlite::params![date, day * 100, category],
                )
                .expect("daily expense should be stored");
        }
        database
            .connection
            .execute(
                "INSERT INTO transactions (date, name, amount_paise, category, account, type)
                 VALUES ('2025-01-29', 'Second category expense', 125, 'Food', 'Cash', 'expense')",
                [],
            )
            .expect("same-day expense in another category should be stored");
        database
            .connection
            .execute(
                "INSERT INTO transactions (date, name, amount_paise, category, account, type)
                 VALUES ('2025-01-29', 'Income', 900000, 'Salary', 'Bank', 'income')",
                [],
            )
            .expect("income should be stored");
        database
            .connection
            .execute(
                "INSERT INTO transactions
                    (date, name, amount_paise, category, account, to_account, type)
                 VALUES ('2025-01-28', 'Transfer', 700000, 'Transfer', 'Cash', 'Bank', 'transfer')",
                [],
            )
            .expect("transfer should be stored");
        database
            .connection
            .execute(
                "INSERT INTO transactions (date, name, amount_paise, category, account, type)
                 VALUES ('2025-01-30', 'Future expense', 800000, 'Other', 'Cash', 'expense')",
                [],
            )
            .expect("future expense should be stored");

        let daily_totals = database
            .daily_expense_totals("2025-01-29")
            .expect("expense history should be aggregated");
        assert_eq!(daily_totals.len(), 29);
        assert_eq!(daily_totals[27], ("2025-01-28".to_owned(), 28.0));
        assert_eq!(daily_totals[28], ("2025-01-29".to_owned(), 30.25));

        let forecast = database
            .forecast("2025-01-30", "2025-01-29")
            .expect("29 days of expenses should produce a forecast");
        assert_eq!(forecast.status, "OK");
        assert_eq!(forecast.days_of_history, 29);
        assert_eq!(forecast.prediction_date, "2025-01-30");
        assert_eq!(forecast.feature_date, "2025-01-29");
        assert!(forecast.predicted_amount.is_some());
    }

    fn transaction_input(
        date: &str,
        name: &str,
        amount: f64,
        category: Option<&str>,
        account: &str,
        to_account: Option<&str>,
        transaction_type: &str,
    ) -> LocalTransactionInput {
        LocalTransactionInput {
            date: date.to_owned(),
            name: name.to_owned(),
            amount,
            category: category.map(str::to_owned),
            account: account.to_owned(),
            to_account: to_account.map(str::to_owned),
            transaction_type: transaction_type.to_owned(),
            note: None,
        }
    }

    #[test]
    fn local_transactions_support_crud_filters_and_expense_summary() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0xB5);
        let database = initialize(directory.path(), &key);

        let food = database
            .create_transaction(&transaction_input(
                "2026-03-04",
                "Campus cafe",
                125.50,
                Some("Food"),
                "Savings",
                None,
                "expense",
            ))
            .expect("expense should be saved");
        assert_eq!(food.amount, 125.50);
        assert_eq!(food.anomaly_status.as_deref(), Some("Normal"));

        database
            .create_transaction(&transaction_input(
                "2026-03-05",
                "Part-time pay",
                500.0,
                Some("Salary"),
                "Savings",
                None,
                "income",
            ))
            .expect("income should be saved");
        database
            .create_transaction(&transaction_input(
                "2026-03-03",
                "Bus fare",
                50.25,
                Some("Transport"),
                "Cash",
                None,
                "expense",
            ))
            .expect("second expense should be saved");
        database
            .create_transaction(&transaction_input(
                "2026-03-06",
                "Move to cash",
                25.0,
                None,
                "Savings",
                Some("Cash"),
                "transfer",
            ))
            .expect("transfer should be saved");

        let listed = database
            .list_transactions(None, None, None, None, None, 50, 0)
            .expect("all transactions should list");
        assert_eq!(listed.count, 4);
        assert_eq!(listed.transactions[0].transaction_type, "transfer");
        assert_eq!(listed.transactions[2].name, "Campus cafe");

        let searched = database
            .list_transactions(None, None, None, None, Some("campus"), 50, 0)
            .expect("matching local transactions should search");
        assert_eq!(searched.count, 1);
        assert_eq!(searched.transactions[0].id, food.id);

        let filtered = database
            .list_transactions(
                Some(&["Food".to_owned()]),
                None,
                Some("expense"),
                None,
                None,
                1,
                0,
            )
            .expect("filtered transactions should list");
        assert_eq!(filtered.count, 1);
        assert_eq!(filtered.transactions[0].id, food.id);

        let summary = database
            .category_summary()
            .expect("expense category summary should be available");
        assert_eq!(summary.total_expense, 175.75);
        assert_eq!(summary.categories.len(), 2);
        assert_eq!(summary.categories[0].name, "Food");
        assert_eq!(summary.categories[0].count, 1);
        assert_eq!(summary.categories[0].percentage, 71.4);
        assert_eq!(summary.categories[1].name, "Transport");
        assert_eq!(summary.categories[1].percentage, 28.6);

        let edited = database
            .update_transaction(
                food.id,
                &transaction_input(
                    "2026-03-04",
                    "Campus cafe revised",
                    130.0,
                    Some("Food"),
                    "Savings",
                    None,
                    "expense",
                ),
            )
            .expect("local transaction should update");
        assert_eq!(edited.name, "Campus cafe revised");
        assert_eq!(edited.amount, 130.0);
        assert_eq!(edited.anomaly_status.as_deref(), Some("Normal"));

        database
            .delete_transaction(food.id)
            .expect("expense should be deleted");
        assert_eq!(
            database
                .list_transactions(None, None, None, None, None, 50, 0)
                .expect("remaining transactions should list")
                .count,
            3
        );
    }

    #[test]
    fn create_request_id_makes_retries_idempotent_and_rejects_reuse() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0xB6);
        let database = initialize(directory.path(), &key);
        let input = transaction_input(
            "2026-03-04",
            "Retry-safe coffee",
            125.50,
            Some("Food"),
            "Savings",
            None,
            "expense",
        );
        let request_id = "38a0aafa-0d6d-4c48-b83f-8aa012d60dc5";

        let created = database
            .create_transaction_with_idempotency(&input, Some(request_id))
            .expect("first request should create a transaction");
        let retried = database
            .create_transaction_with_idempotency(&input, Some(request_id))
            .expect("a retry with identical data should return the original row");
        assert_eq!(retried.id, created.id);

        let different_input = transaction_input(
            "2026-03-04",
            "Retry-safe coffee",
            126.0,
            Some("Food"),
            "Savings",
            None,
            "expense",
        );
        assert!(
            database
                .create_transaction_with_idempotency(&different_input, Some(request_id))
                .is_err()
        );
        assert_eq!(
            database
                .list_transactions(None, None, None, None, None, 50, 0)
                .expect("only the original transaction should remain")
                .count,
            1
        );
    }

    #[test]
    fn dashboard_and_ml_queries_reflect_type_date_category_edits_and_deletions() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0xB7);
        let database = initialize(directory.path(), &key);
        let moved_expense = database
            .create_transaction(&transaction_input(
                "2025-12-31",
                "Moved purchase",
                75.0,
                Some("Food"),
                "Cash",
                None,
                "expense",
            ))
            .expect("expense should be stored");
        database
            .create_transaction(&transaction_input(
                "2026-01-31",
                "January groceries",
                125.0,
                Some("Food"),
                "Cash",
                None,
                "expense",
            ))
            .expect("January expense should be stored");
        database
            .create_transaction(&transaction_input(
                "2026-01-31",
                "January salary",
                500.0,
                Some("Salary"),
                "Savings",
                None,
                "income",
            ))
            .expect("January income should be stored");
        database
            .create_transaction(&transaction_input(
                "2026-02-01",
                "February lunch",
                25.0,
                Some("Food"),
                "Cash",
                None,
                "expense",
            ))
            .expect("February expense should be stored");
        database
            .create_transaction(&transaction_input(
                "2025-02-01",
                "Earlier income",
                700.0,
                Some("Salary"),
                "Savings",
                None,
                "income",
            ))
            .expect("earlier income should be stored");

        let before_edit = database
            .dashboard_summary("2026-02-01")
            .expect("dashboard should aggregate all saved transactions");
        assert_eq!(before_edit.total_count, 5);
        assert_eq!(before_edit.total_expenses, 225.0);
        assert_eq!(before_edit.total_income, 1_200.0);
        assert_eq!(before_edit.monthly_expenses, 25.0);
        assert_eq!(before_edit.monthly_income, 0.0);
        assert_eq!(
            before_edit
                .trend_data
                .iter()
                .map(|day| day.date.as_str())
                .collect::<Vec<_>>(),
            vec!["2026-01-31", "2026-02-01"]
        );

        let edited = database
            .update_transaction(
                moved_expense.id,
                &transaction_input(
                    "2026-02-02",
                    "Moved income",
                    75.0,
                    Some("Salary"),
                    "Savings",
                    None,
                    "income",
                ),
            )
            .expect("editing should update the original transaction");
        assert_eq!(edited.id, moved_expense.id);
        assert_eq!(edited.anomaly_status.as_deref(), Some("Not Applicable"));
        let after_edit = database
            .dashboard_summary("2026-02-02")
            .expect("dashboard should reflect the edit");
        assert_eq!(after_edit.total_count, 5);
        assert_eq!(after_edit.total_expenses, 150.0);
        assert_eq!(after_edit.total_income, 1_275.0);
        assert_eq!(after_edit.monthly_expenses, 25.0);
        assert_eq!(after_edit.monthly_income, 75.0);
        assert_eq!(
            database
                .daily_expense_totals("2026-02-02")
                .expect("Model 2 should query current expense rows")
                .iter()
                .map(|(date, _)| date.as_str())
                .collect::<Vec<_>>(),
            vec!["2026-01-31", "2026-02-01"]
        );

        let before_delete = database
            .cashflow_forecast("2026-02-02")
            .expect("Model 3 should read current local transactions");
        assert_eq!(before_delete.status, "ok");
        database
            .delete_transaction(moved_expense.id)
            .expect("edited income should be deleted");
        let after_delete = database
            .dashboard_summary("2026-02-02")
            .expect("dashboard should reflect the deletion");
        assert_eq!(after_delete.total_count, 4);
        assert_eq!(after_delete.total_expenses, 150.0);
        assert_eq!(after_delete.total_income, 1_200.0);
        let after_delete_forecast = database
            .cashflow_forecast("2026-02-02")
            .expect("Model 3 should no longer include the deleted transaction");
        assert_eq!(after_delete_forecast.status, "ok");
        assert_ne!(
            before_delete.predicted_expense_next_7_days,
            after_delete_forecast.predicted_expense_next_7_days
        );
    }

    #[test]
    fn csv_export_quotes_fields_and_contains_all_transaction_types() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0xB8);
        let database = initialize(directory.path(), &key);
        assert_eq!(
            database.export_transactions_csv().err(),
            Some("There are no local transactions to export.")
        );
        let mut expense = transaction_input(
            "2026-03-04",
            "Cafe, \"Central\"",
            125.50,
            Some("Food"),
            "Savings",
            None,
            "expense",
        );
        expense.note = Some("Line one\nLine two".to_owned());
        database
            .create_transaction(&expense)
            .expect("expense should be saved");
        database
            .create_transaction(&transaction_input(
                "2026-03-05",
                "Salary",
                500.0,
                Some("Salary"),
                "Savings",
                None,
                "income",
            ))
            .expect("income should be saved");
        database
            .create_transaction(&transaction_input(
                "2026-03-06",
                "Transfer",
                25.0,
                None,
                "Savings",
                Some("Cash"),
                "transfer",
            ))
            .expect("transfer should be saved");

        let csv = database
            .export_transactions_csv()
            .expect("all stored transaction types should export");
        assert!(csv.starts_with("id,date,name,amount,category,account,to_account,type,note,"));
        assert!(csv.contains("\"Cafe, \"\"Central\"\"\""));
        assert!(csv.contains("\"Line one\nLine two\""));
        assert!(csv.contains("125.50,Food,Savings,,expense,"));
        assert!(csv.contains("500.00,Salary,Savings,,income,"));
        assert!(csv.contains("25.00,Transfer,Savings,Cash,transfer,"));
        assert!(!csv.contains("database.key"));
    }

    #[test]
    fn version_one_database_is_migrated_without_changing_prototype_rows() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0xC6);
        let path = directory.path().join(DATABASE_FILE);
        {
            let connection =
                Connection::open(&path).expect("temporary SQLCipher database should open");
            apply_encryption_key(&connection, &key).expect("SQLCipher key should apply");
            connection
                .execute_batch(
                    "CREATE TABLE prototype_transactions (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        description TEXT NOT NULL,
                        amount_paise INTEGER NOT NULL,
                        category TEXT NOT NULL,
                        created_at TEXT NOT NULL
                    );
                    INSERT INTO prototype_transactions
                        (description, amount_paise, category, created_at)
                    VALUES ('Existing prototype row', 1234, 'Food', '2026-03-01T00:00:00Z');
                    PRAGMA user_version = 1;",
                )
                .expect("version-one schema and sample row should exist");
        }

        let database = EncryptedDatabase::open_with_key(&path, &key)
            .expect("version-one database should migrate");
        let existing = database.list().expect("prototype row should remain");
        assert_eq!(existing.len(), 1);
        assert_eq!(existing[0].description, "Existing prototype row");
        assert_eq!(
            database
                .connection
                .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                .expect("schema version should be readable"),
            3
        );
        database
            .create_transaction(&transaction_input(
                "2026-03-04",
                "New local transaction",
                10.0,
                Some("Food"),
                "Cash",
                None,
                "expense",
            ))
            .expect("new table should be ready after migration");
    }

    #[test]
    fn version_two_transaction_database_adds_idempotency_without_losing_rows() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0xC7);
        let path = directory.path().join(DATABASE_FILE);
        {
            let connection =
                Connection::open(&path).expect("temporary SQLCipher database should open");
            apply_encryption_key(&connection, &key).expect("SQLCipher key should apply");
            connection
                .execute_batch(
                    "CREATE TABLE transactions (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        date TEXT NOT NULL,
                        name TEXT NOT NULL,
                        amount_paise INTEGER NOT NULL,
                        category TEXT NOT NULL,
                        account TEXT NOT NULL,
                        to_account TEXT,
                        type TEXT NOT NULL,
                        note TEXT,
                        anomaly_status TEXT,
                        anomaly_score REAL,
                        created_at TEXT NOT NULL
                            DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
                    );
                    INSERT INTO transactions
                        (date, name, amount_paise, category, account, type, created_at)
                    VALUES ('2026-03-01', 'Retained version-two row', 500, 'Food',
                        'Cash', 'expense', '2026-03-01T00:00:00Z');
                    PRAGMA user_version = 2;",
                )
                .expect("version-two schema and sample row should exist");
        }

        let database = EncryptedDatabase::open_with_key(&path, &key)
            .expect("version-two database should migrate");
        assert_eq!(
            database
                .connection
                .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                .expect("schema version should be readable"),
            3
        );
        assert_eq!(
            database
                .list_transactions(None, None, None, None, None, 50, 0)
                .expect("legacy transaction should remain readable")
                .transactions[0]
                .name,
            "Retained version-two row"
        );
        database
            .create_transaction_with_idempotency(
                &transaction_input(
                    "2026-03-02",
                    "After migration",
                    10.0,
                    Some("Food"),
                    "Cash",
                    None,
                    "expense",
                ),
                Some("38a0aafa-0d6d-4c48-b83f-8aa012d60dc6"),
            )
            .expect("new idempotent creates should work after migration");
    }

    #[test]
    fn local_transaction_validation_rejects_invalid_date_amount_and_transfer() {
        assert!(amount_to_paise(12.34).is_ok());
        assert!(amount_to_paise(12.345).is_err());
        assert!(amount_to_paise(1_000_000_000.01).is_ok());

        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0xD7);
        let database = initialize(directory.path(), &key);

        for invalid in [
            transaction_input(
                "2025-02-29",
                "Invalid date",
                1.0,
                Some("Food"),
                "Savings",
                None,
                "expense",
            ),
            transaction_input(
                "2026-03-01",
                "Invalid amount",
                1.001,
                Some("Food"),
                "Savings",
                None,
                "expense",
            ),
            transaction_input(
                "2026-03-01",
                "Above supported amount",
                1_000_000_000.01,
                Some("Food"),
                "Savings",
                None,
                "expense",
            ),
            transaction_input(
                "2026-03-01",
                "Invalid transfer",
                1.0,
                None,
                "Savings",
                Some("Savings"),
                "transfer",
            ),
        ] {
            assert!(database.create_transaction(&invalid).is_err());
        }

        assert_eq!(
            database
                .list_transactions(None, None, None, None, None, 50, 0)
                .expect("invalid inputs should not be stored")
                .count,
            0
        );
    }

    #[test]
    fn saved_expenses_store_python_reference_anomaly_results() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0xE8);
        let database = initialize(directory.path(), &key);

        let transaction = database
            .create_transaction(&transaction_input(
                "2026-03-01",
                "Fictional high expense",
                1_500.0,
                Some("Food"),
                "Cash",
                None,
                "expense",
            ))
            .expect("expense should be saved with its local analysis");
        assert_eq!(transaction.anomaly_status.as_deref(), Some("Anomaly"));
        let score = transaction
            .anomaly_score
            .expect("model score should be stored");
        assert!((score - -0.042354079970890024).abs() <= 1e-6);
    }

    #[test]
    fn local_analysis_uses_only_same_category_history_on_or_before_the_date() {
        let directory = tempdir().expect("temporary directory should be available");
        let key = test_key(0xF9);
        let database = initialize(directory.path(), &key);
        for (index, amount) in [
            100.0, 110.0, 120.0, 130.0, 140.0, 150.0, 160.0, 170.0, 180.0, 190.0,
        ]
        .into_iter()
        .enumerate()
        {
            database
                .create_transaction(&transaction_input(
                    &format!("2026-03-{:02}", index + 1),
                    "Fictional history",
                    amount,
                    Some("Food"),
                    "Cash",
                    None,
                    "expense",
                ))
                .expect("historical expense should be saved");
        }
        database
            .create_transaction(&transaction_input(
                "2026-03-12",
                "Future date expense",
                10_000.0,
                Some("Food"),
                "Cash",
                None,
                "expense",
            ))
            .expect("future dated expense should be saved");

        let result = database
            .analyze_expense(30_000, "Food", "2026-03-11")
            .expect("local model should analyze against prior history");
        assert_eq!(result.status, "Anomaly");
        assert_eq!(result.scoring_method, "personal_modified_zscore");
        assert!((result.category_zscore.expect("personal score") - 4.1819).abs() <= 1e-6);
    }
}
