#[cfg(windows)]
mod database;

#[cfg(target_os = "android")]
mod android_database;

#[cfg(target_os = "android")]
mod offline_anomaly;

#[cfg(target_os = "android")]
mod offline_forecast;

#[cfg(target_os = "android")]
mod offline_cashflow;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(windows)]
    let builder = builder
        .manage(database::DatabaseState::default())
        .invoke_handler(tauri::generate_handler![
            database::initialize_prototype_database,
            database::list_prototype_transactions,
            database::add_prototype_transaction,
            database::update_prototype_transaction,
            database::delete_prototype_transaction,
        ]);

    #[cfg(target_os = "android")]
    let builder =
        builder
            .plugin(android_database::plugin())
            .invoke_handler(tauri::generate_handler![
                android_database::initialize_prototype_database,
                android_database::list_prototype_transactions,
                android_database::add_prototype_transaction,
                android_database::update_prototype_transaction,
                android_database::delete_prototype_transaction,
                android_database::create_local_transaction,
                android_database::update_local_transaction,
                android_database::analyze_local_expense,
                android_database::list_local_transactions,
                android_database::local_category_summary,
                android_database::delete_local_transaction,
                android_database::local_expense_forecast,
                android_database::local_cashflow_forecast,
                android_database::local_dashboard_summary,
                android_database::export_local_transactions_csv,
                android_database::open_mailto_draft,
            ]);

    builder
        .setup(|app| {
            if cfg!(debug_assertions) {
                app.handle().plugin(
                    tauri_plugin_log::Builder::default()
                        .level(log::LevelFilter::Info)
                        .build(),
                )?;
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while building tauri application");
}
