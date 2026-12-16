mod apps;
mod marketplace;

use apps::my_remote_servers::RemoteState;
use apps::ping_pong::PingState;
use apps::processes::SystemState;
use apps::share_network::ShareState;
use apps::share_scp::ScpState;
use marketplace::MarketplaceState;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(SystemState::default())
        .manage(PingState::default())
        .manage(ShareState::default())
        .manage(ScpState::default())
        .setup(|app| {
            let app_data_dir = app.path().app_data_dir()?;
            app.manage(RemoteState::open(&app_data_dir)?);
            app.manage(MarketplaceState::open(app_data_dir));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            marketplace::marketplace_state,
            marketplace::marketplace_catalog,
            marketplace::marketplace_set_installed,
            marketplace::marketplace_set_order,
            marketplace::marketplace_add_repository,
            marketplace::marketplace_add_zip,
            marketplace::marketplace_download,
            marketplace::marketplace_remove,
            apps::processes::processes_list,
            apps::my_pc::my_pc_info,
            apps::my_network::network_adapters,
            apps::my_disks::disks_list,
            apps::my_files::files_home,
            apps::my_files::files_list,
            apps::my_files::files_create_file,
            apps::my_files::files_create_dir,
            apps::my_files::files_rename,
            apps::my_files::files_delete,
            apps::my_files::files_permissions,
            apps::my_files::files_set_permissions,
            apps::file_io::file_info,
            apps::file_io::file_export,
            apps::file_io::report_save,
            apps::pdf_tools::pdf_info,
            apps::pdf_tools::pdf_crop,
            apps::pdf_tools::pdf_merge,
            apps::convert::convert_engine,
            apps::convert::convert_pdf_to_word,
            apps::convert::convert_word_to_pdf,
            apps::share_network::share_start,
            apps::share_network::share_status,
            apps::share_network::share_stop,
            apps::share_scp::scp_connect,
            apps::share_scp::scp_list,
            apps::share_scp::scp_upload,
            apps::share_scp::scp_download,
            apps::share_scp::scp_disconnect,
            apps::ssh::remote_host_key_accept,
            apps::ping_pong::ping_run,
            apps::ping_pong::ping_stop,
            apps::my_remote_servers::remote_servers_list,
            apps::my_remote_servers::remote_servers_save,
            apps::my_remote_servers::remote_servers_delete,
            apps::my_remote_servers::remote_servers_set_secret,
            apps::my_remote_servers::remote_servers_has_secret,
            apps::my_remote_servers::remote_servers_ping,
            apps::my_remote_servers::remote_servers_ping_all,
            apps::my_remote_servers::remote_servers_summary,
            apps::my_remote_servers::remote_student_get,
            apps::my_remote_servers::remote_student_set,
            apps::my_remote_servers::remote_lab_prepare,
            apps::my_remote_servers::remote_lab_prepare_all,
            apps::my_remote_servers::remote_activity_pending,
            apps::my_remote_servers::remote_activity_sync,
            apps::my_remote_servers::remote_settings_get,
            apps::my_remote_servers::remote_settings_set,
            apps::my_remote_servers::remote_session_open,
            apps::my_remote_servers::remote_session_close,
            apps::my_remote_servers::remote_session_status,
            apps::my_remote_servers::remote_connect,
            apps::my_remote_servers::remote_disconnect,
            apps::my_remote_servers::history::remote_history_list,
            apps::my_remote_servers::history::remote_history_export,
            apps::my_remote_servers::monitoring::remote_monitor_info,
            apps::my_remote_servers::monitoring::remote_monitor_start,
            apps::my_remote_servers::monitoring::remote_monitor_stop,
            apps::my_remote_servers::processes::remote_processes_list,
            apps::my_remote_servers::processes::remote_process_stop,
            apps::my_remote_servers::processes::remote_services_list,
            apps::my_remote_servers::processes::remote_service_action,
            apps::my_remote_servers::files::remote_files_home,
            apps::my_remote_servers::files::remote_files_list,
            apps::my_remote_servers::files::remote_files_mkdir,
            apps::my_remote_servers::files::remote_files_copy,
            apps::my_remote_servers::transfers::remote_upload,
            apps::my_remote_servers::transfers::remote_download,
            apps::my_remote_servers::transfers::remote_transfer_pause,
            apps::my_remote_servers::transfers::remote_transfer_cancel,
            apps::my_remote_servers::transfers::remote_recovery_list,
            apps::my_remote_servers::transfers::remote_recovery_download,
            apps::my_remote_servers::backups::remote_backup_create,
            apps::my_remote_servers::backups::remote_backups_list,
            apps::my_remote_servers::backups::remote_backup_delete,
            apps::my_remote_servers::backups::remote_backup_restore,
            apps::my_remote_servers::network::remote_net_tcp_check,
            apps::my_remote_servers::network::remote_net_ping,
            apps::my_remote_servers::network::remote_net_interfaces,
            apps::my_remote_servers::terminal::remote_terminal_open,
            apps::my_remote_servers::terminal::remote_terminal_write,
            apps::my_remote_servers::terminal::remote_terminal_resize,
            apps::my_remote_servers::terminal::remote_terminal_close,
            apps::my_remote_servers::optimizer::remote_optimize_scan,
            apps::my_remote_servers::optimizer::remote_optimize_apply,
            apps::my_remote_servers::report::remote_report_build,
            apps::my_remote_servers::report::remote_report_text,
            apps::my_remote_servers::report::remote_report_save_remote,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
