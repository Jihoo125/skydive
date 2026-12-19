pub mod agent;
pub mod ai;
pub mod commands;
pub mod error;
pub mod interaction;
pub mod logging;
pub mod models;
pub mod overlay;
pub mod perception;
pub mod safety;
pub mod storage;
pub mod voice;

use crate::agent::{TaskOrchestrator, TauriEventSink};
use crate::ai::EndpointManager;
use crate::commands::{register_global_shortcuts, AppState};
use crate::logging::DiagnosticLogger;
use crate::storage::credentials::default_credential_store;
use crate::storage::Database;
use crate::voice::VoiceService;
use std::sync::Arc;
use tauri::Manager;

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
            let orchestrator =
                TaskOrchestrator::new(db.clone(), endpoints.clone(), logger.clone());
            let voice = VoiceService::new(credentials, logger.clone());

            orchestrator.attach_sink(Arc::new(TauriEventSink::new(app.handle().clone())));

            let settings = db.load_settings().unwrap_or_default();

            // Configure overlay window to be permanently click-through when shown
            if let Some(overlay_win) = app.get_webview_window("overlay") {
                let _ = overlay_win.set_ignore_cursor_events(true);
                let _ = overlay_win.hide();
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
                voice,
                logger,
            });

            let _ = register_global_shortcuts(app.handle(), &settings);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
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
            commands::get_monitors,
            commands::get_visible_windows,
            commands::capture_desktop_preview,
            commands::get_agent_state,
            commands::start_agent_task,
            commands::stop_agent_task,
            commands::pause_agent_task,
            commands::resume_agent_task,
            commands::resolve_approval,
            commands::reply_to_agent,
            commands::transcribe_voice,
            commands::synthesize_voice,
            commands::interrupt_voice,
            commands::list_task_sessions,
            commands::list_session_events,
            commands::clear_task_history,
            commands::list_diagnostic_logs,
            commands::clear_diagnostic_logs,
            commands::export_diagnostic_logs,
            commands::get_system_diagnostics,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Open Skydive");
}
