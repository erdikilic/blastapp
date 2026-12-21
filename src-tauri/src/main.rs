//! BlastApp desktop shell: Tauri commands over `blastapp-core`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod state;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state::AppState::new())
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::get_settings,
            commands::save_settings,
            commands::tools_status,
            commands::discover_samples,
            commands::default_params,
            commands::preflight,
            commands::start_run,
            commands::resume_run,
            commands::cancel_run,
            commands::list_runs,
            commands::get_run,
            commands::delete_run,
            commands::report_open,
            commands::report_page,
            commands::report_overview,
            commands::export_xlsx,
            commands::export_tsv,
            commands::db_inventory,
            commands::db_select,
            commands::db_import,
            commands::db_set_root,
            commands::db_find_roots,
            commands::db_check_update,
            commands::db_download,
            commands::db_cancel,
        ])
        .run(tauri::generate_context!())
        .expect("failed to start BlastApp");
}
