#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bootstrap;
mod commands;
mod state;

use std::path::PathBuf;
use std::sync::Arc;

use bootstrap::{ensure_user_config, init_bundled_resources, start_background_services};
use desktopmax_conversations::EventBus;
use desktopmax_core::{AppConfig, ModeId, Session};
use state::AppState;
use tokio::sync::Mutex;
use tracing_subscriber::EnvFilter;

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .init();

    ensure_user_config();
    desktopmax_core::paths::init_resource_env();
    let config = AppConfig::load().unwrap_or_default();
    let workdir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mode = ModeId::from_str_id(&config.app.default_mode).unwrap_or(ModeId::Chat);
    let session = Session::new(mode, workdir);
    let boot_config = config.clone();
    let event_bus = Arc::new(EventBus::default());
    let app_state = AppState::new(config, session, event_bus);

    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .setup(move |app| {
            init_bundled_resources(app.handle());
            let cfg = boot_config.clone();
            tauri::async_runtime::spawn(async move {
                start_background_services(&cfg).await;
            });
            Ok(())
        })
        .manage(Mutex::new(app_state))
        .invoke_handler(tauri::generate_handler![
            commands::settings::get_dashboard,
            commands::settings::get_settings,
            commands::settings::save_settings,
            commands::settings::list_models,
            commands::settings::test_connection,
            commands::chat::send_message,
            commands::settings::list_skills,
            commands::conversations::conversation_list,
            commands::conversations::conversation_get,
            commands::conversations::conversation_create,
            commands::conversations::conversation_switch,
            commands::conversations::conversation_append_message,
            commands::conversations::conversation_search,
            commands::conversations::conversation_update_meta,
            commands::conversations::conversation_set_active_branch,
            commands::conversations::conversation_regenerate,
            commands::conversations::conversation_edit_turn,
            commands::conversations::conversation_message_siblings,
            commands::conversations::conversation_fork,
            commands::conversations::conversation_export,
            commands::conversations::conversation_add_tag,
            commands::conversations::conversation_remove_tag,
            commands::conversations::conversation_semantic_search,
            commands::conversations::conversation_branches,
            commands::conversations::conversation_set_system_prompt,
            commands::prompts::prompt_list,
            commands::prompts::prompt_get,
            commands::prompts::prompt_get_version,
            commands::prompts::prompt_create,
            commands::prompts::prompt_fork,
            commands::prompts::prompt_version_create,
            commands::prompts::prompt_version_list,
            commands::prompts::prompt_set_current_version,
            commands::prompts::prompt_search,
            commands::prompts::prompt_diff,
            commands::conversations::get_context_budget,
            commands::chat::stop_generation,
            commands::memory::memory_list_pending,
            commands::memory::memory_list_saved,
            commands::memory::memory_approve,
            commands::memory::memory_dismiss,
            commands::memory::memory_update,
            commands::memory::memory_add,
            commands::memory::memory_delete,
            commands::memory::memory_list_questions,
            commands::memory::memory_resolve,
            commands::knowledge::knowledge_list_sources,
            commands::knowledge::knowledge_list_scopes,
            commands::knowledge::knowledge_set_scope,
            commands::knowledge::knowledge_set_source_enabled,
            commands::feedback::feedback_submit,
            commands::feedback::feedback_get_message,
            commands::feedback::feedback_get_conversation,
            commands::feedback::feedback_analytics,
            commands::feedback::feedback_export,
        ])
        .run(tauri::generate_context!())
        .expect("error while running DesktopMax");
}
