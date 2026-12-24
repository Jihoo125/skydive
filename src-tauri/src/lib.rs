pub mod agent;
pub mod ai;
pub mod cli;
pub mod commands;
pub mod error;
pub mod gui;
pub mod interaction;
pub mod local_llm;
pub mod logging;
pub mod models;
pub mod overlay;
pub mod perception;
pub mod safety;
pub mod storage;
pub mod vault;
pub mod voice;

use crate::agent::{TaskOrchestrator, TauriEventSink};
use crate::ai::EndpointManager;
use crate::commands::{register_global_shortcuts, AppState};
use crate::local_llm::LocalLlmManager;
use crate::logging::DiagnosticLogger;
use crate::storage::credentials::default_credential_store;
use crate::storage::Database;
use crate::vault::CredentialVault;
use crate::voice::VoiceService;
use std::sync::Arc;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("OpenSkydive"));
            let db_path = data_dir.join("openskydive.db");
            let log_dir = data_dir.join("logs");

            let logger = DiagnosticLogger::new(Some(&log_dir));

            // Install panic hook so any unexpected runtime panic is logged cleanly
            let panic_logger = logger.clone();
            std::panic::set_hook(Box::new(move |info| {
                let loc = info
                    .location()
                    .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                    .unwrap_or_else(|| "unknown".into());
                let payload = info
                    .payload()
                    .downcast_ref::<&str>()
                    .copied()
                    .or_else(|| info.payload().downcast_ref::<String>().map(|s| s.as_str()))
                    .unwrap_or("non-string panic payload");
                panic_logger.error("panic", format!("Unhandled panic at {}: {}", loc, payload));
            }));

            let db = Database::open(&db_path)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
            let credentials = default_credential_store();
            let endpoints = EndpointManager::new(db.clone(), credentials.clone(), logger.clone());
            let vault = CredentialVault::new(db.clone(), credentials.clone(), logger.clone());
            let orchestrator =
                TaskOrchestrator::new(db.clone(), endpoints.clone(), logger.clone());
            orchestrator.attach_vault(vault.clone());
            let voice = VoiceService::new(credentials, logger.clone());
            let local_llm = LocalLlmManager::new(
                &data_dir,
                db.clone(),
                endpoints.clone(),
                logger.clone(),
            );

            orchestrator.attach_sink(Arc::new(TauriEventSink::new(app.handle().clone())));

            let settings = db.load_settings().unwrap_or_default();

            // Configure overlay window to be permanently click-through when shown
            if let Some(overlay_win) = app.get_webview_window("overlay") {
                let _ = overlay_win.set_ignore_cursor_events(true);
                let _ = overlay_win.hide();
            }

            // Build native Windows System Tray icon & menu
            if let (Ok(show_i), Ok(mini_i), Ok(stop_i), Ok(quit_i)) = (
                MenuItem::with_id(app, "tray_show", "Show / Focus Open Skydive", true, None::<&str>),
                MenuItem::with_id(app, "tray_mini", "Toggle Mini Command Bar", true, None::<&str>),
                MenuItem::with_id(app, "tray_stop", "Emergency Stop Active Task", true, None::<&str>),
                MenuItem::with_id(app, "tray_quit", "Quit Open Skydive", true, None::<&str>),
            ) {
                if let Ok(menu) = Menu::with_items(app, &[&show_i, &mini_i, &stop_i, &quit_i]) {
                    let mut tray_builder = TrayIconBuilder::with_id("open-skydive-tray")
                        .menu(&menu)
                        .tooltip("Open Skydive — AI Desktop Agent")
                        .show_menu_on_left_click(false)
                        .on_menu_event(|app_handle, event| match event.id.as_ref() {
                            "tray_show" => {
                                if let Some(win) = app_handle.get_webview_window("main") {
                                    let _ = win.unminimize();
                                    let _ = win.show();
                                    let _ = win.set_focus();
                                }
                            }
                            "tray_mini" => {
                                let _ = app_handle.emit("ui://toggle-mini-mode", ());
                                if let Some(win) = app_handle.get_webview_window("main") {
                                    let _ = win.unminimize();
                                    let _ = win.show();
                                    let _ = win.set_focus();
                                }
                            }
                            "tray_stop" => {
                                if let Some(st) = app_handle.try_state::<AppState>() {
                                    st.orchestrator.cancel_current_task();
                                    st.voice.interrupt();
                                }
                            }
                            "tray_quit" => {
                                if let Some(st) = app_handle.try_state::<AppState>() {
                                    st.orchestrator.cancel_current_task();
                                    st.local_llm.stop_server_sync();
                                }
                                app_handle.exit(0);
                            }
                            _ => {}
                        })
                        .on_tray_icon_event(|tray, event| {
                            if let TrayIconEvent::Click {
                                button: MouseButton::Left,
                                button_state: MouseButtonState::Up,
                                ..
                            } = event
                            {
                                let app_handle = tray.app_handle();
                                if let Some(win) = app_handle.get_webview_window("main") {
                                    let _ = win.unminimize();
                                    let _ = win.show();
                                    let _ = win.set_focus();
                                }
                            }
                        });

                    if let Some(icon) = app.default_window_icon().cloned() {
                        tray_builder = tray_builder.icon(icon);
                    }
                    let _ = tray_builder.build(app);
                }
            }

            logger.info(
                "app",
                format!(
                    "Open Skydive v{} started (db={})",
                    env!("CARGO_PKG_VERSION"),
                    db_path.display()
                ),
            );

            app.manage(AppState {
                db,
                endpoints,
                orchestrator,
                vault,
                voice,
                local_llm,
                logger,
            });

            let _ = register_global_shortcuts(app.handle(), &settings);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::export_settings_json,
            commands::import_settings_json,
            commands::set_voice_api_key,
            commands::list_endpoints,
            commands::upsert_endpoint,
            commands::duplicate_endpoint,
            commands::delete_endpoint,
            commands::set_default_endpoint,
            commands::export_endpoints,
            commands::import_endpoints,
            commands::test_endpoint_connection,
            commands::test_endpoint_vision,
            commands::fetch_endpoint_models,
            commands::discover_local_models,
            commands::list_workflows,
            commands::upsert_workflow,
            commands::delete_workflow,
            commands::export_workflows_json,
            commands::import_workflows_json,
            commands::run_workflow,
            commands::list_vault_entries,
            commands::upsert_vault_entry,
            commands::delete_vault_entry,
            commands::reply_with_vault_secret,
            commands::set_mini_mode,
            commands::check_for_updates,
            commands::export_session_markdown,
            commands::export_session_json,
            commands::list_memories,
            commands::upsert_memory,
            commands::delete_memory,
            commands::get_monitors,
            commands::get_visible_windows,
            commands::capture_desktop_preview,
            commands::get_agent_state,
            commands::start_agent_task,
            commands::stop_agent_task,
            commands::pause_agent_task,
            commands::resume_agent_task,
            commands::step_once_agent_task,
            commands::resolve_approval,
            commands::reply_to_agent,
            commands::inject_user_guidance,
            commands::enqueue_agent_task,
            commands::remove_queued_task,
            commands::clear_task_queue,
            commands::transcribe_voice,
            commands::synthesize_voice,
            commands::interrupt_voice,
            commands::list_task_sessions,
            commands::list_session_events,
            commands::list_task_checkpoints,
            commands::delete_task_session,
            commands::clear_task_history,
            commands::list_file_backups,
            commands::restore_file_backup,
            commands::delete_file_backup,
            commands::diff_file_backup,
            commands::prune_file_backups,
            commands::list_diagnostic_logs,
            commands::clear_diagnostic_logs,
            commands::export_diagnostic_logs,
            commands::get_system_diagnostics,
            commands::get_cli_path_status,
            commands::install_cli_path,
            commands::uninstall_cli_path,
            commands::get_local_llm_status,
            commands::detect_local_llm_hardware,
            commands::save_local_llm_settings,
            commands::install_local_llm,
            commands::cancel_local_llm_download,
            commands::start_local_llm_server,
            commands::stop_local_llm_server,
            commands::uninstall_local_llm,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Open Skydive")
        .run(|app_handle, event| {
            if let tauri::RunEvent::Exit = event {
                if let Some(st) = app_handle.try_state::<AppState>() {
                    st.local_llm.stop_server_sync();
                }
            }
        });
}
