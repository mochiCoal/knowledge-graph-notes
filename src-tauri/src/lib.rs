mod commands;
mod db;
mod models;
mod point_path;
pub mod rag;
mod text;

use std::sync::Arc;

use tauri::Manager;

use rag::cloud_embedding::UreqCloudHttpTransport;
use rag::credentials::SystemCredentialStore;
use rag::embedding::EmbeddingEngineRegistry;
use rag::indexer::{IndexService, TauriEventSink};

#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            db::initialize_database(app.handle()).map_err(std::io::Error::other)?;

            let db_path = db::database_path(app.handle()).map_err(std::io::Error::other)?;
            let resource_dir = app.path().resource_dir().ok();
            let app_data_dir = app.path().app_data_dir().ok();
            #[cfg(debug_assertions)]
            let resource_dir = rag::model_dir::prefer_dev_resource_dir(
                resource_dir,
                app_data_dir.as_deref(),
                Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR"))),
            );
            let registry = Arc::new(
                EmbeddingEngineRegistry::new(resource_dir, app_data_dir).with_cloud(
                    Arc::new(SystemCredentialStore::new()),
                    Arc::new(UreqCloudHttpTransport::new()),
                ),
            );
            let sink = Arc::new(TauriEventSink::new(app.handle().clone()));
            let service =
                IndexService::new(db_path, registry, sink).map_err(std::io::Error::other)?;
            service
                .recover_after_startup()
                .map_err(std::io::Error::other)?;
            let _ = service.auto_increment_after_startup();
            app.manage(service);

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            greet,
            commands::course::list_courses,
            commands::course::get_course,
            commands::course::create_course,
            commands::course::update_course,
            commands::course::delete_course,
            commands::course_transfer::export_course_package,
            commands::course_transfer::import_course_package,
            commands::knowledge_point::list_knowledge_points,
            commands::knowledge_point::list_knowledge_points_by_course,
            commands::knowledge_point::get_knowledge_point_tree,
            commands::knowledge_point::get_knowledge_point_detail,
            commands::knowledge_point::create_knowledge_point,
            commands::knowledge_point::update_knowledge_point,
            commands::knowledge_point::move_knowledge_point,
            commands::knowledge_point::move_knowledge_point_to_course,
            commands::knowledge_point::delete_knowledge_point,
            commands::note::get_note,
            commands::note::save_note,
            commands::note::delete_note,
            commands::note::list_notes,
            commands::note::search_notes,
            commands::note::export_note_markdown,
            commands::note::read_markdown_file,
            commands::tag::list_tags,
            commands::tag::list_tag_overview,
            commands::tag::search_tags,
            commands::tag::create_tag,
            commands::tag::update_tag,
            commands::tag::delete_tag,
            commands::tag::list_note_tags,
            commands::tag::attach_note_tag,
            commands::tag::detach_note_tag,
            commands::relation::list_relations,
            commands::relation::list_relation_details,
            commands::relation::list_relation_details_for_point,
            commands::relation::list_relation_details_by_course,
            commands::relation::create_relation,
            commands::relation::update_relation,
            commands::relation::delete_relation,
            commands::relation::list_relation_types,
            commands::relation::create_relation_type,
            commands::relation::update_relation_type,
            commands::relation::delete_relation_type,
            commands::relation::generate_relation_suggestions,
            commands::relation::list_relation_suggestions,
            commands::relation::accept_relation_suggestion,
            commands::relation::reject_relation_suggestion,
            commands::dashboard::get_dashboard_overview,
            commands::search::global_search,
            commands::backup::get_database_info,
            commands::backup::backup_database,
            commands::backup::restore_database,
            commands::rag::get_backend_settings,
            commands::rag::update_backend_settings,
            commands::rag::grant_cloud_consent,
            commands::rag::revoke_cloud_consent,
            commands::rag::list_inference_providers,
            commands::rag::upsert_inference_provider,
            commands::rag::set_provider_api_key,
            commands::rag::delete_provider_api_key,
            commands::rag::delete_inference_provider,
            commands::rag::list_embedding_profiles,
            commands::rag::create_embedding_profile,
            commands::rag::update_embedding_profile,
            commands::rag::delete_embedding_profile,
            commands::rag::set_active_embedding_profile,
            commands::rag::set_cloud_embedding_profile,
            commands::rag::preview_cloud_scope,
            commands::rag::start_index_build,
            commands::rag::cancel_index_build,
            commands::rag::get_index_status,
            commands::rag::query_index,
            commands::rag::query_retrieval,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
