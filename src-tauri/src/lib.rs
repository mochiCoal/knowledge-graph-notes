mod assistant;
mod backup;
mod cloud_backup;
mod commands;
mod db;
mod materials;
mod models;
mod note_images;
mod point_path;
pub mod rag;
#[allow(dead_code)] // 复习模块在 T3/T7 逐步接入
mod review;
mod text;

#[cfg(test)]
mod test_support;

use std::sync::Arc;

use tauri::Manager;

use rag::cloud_embedding::UreqCloudHttpTransport;
use rag::credentials::{CredentialStore, SystemCredentialStore};
use rag::embedding::EmbeddingEngineRegistry;
use rag::indexer::{IndexService, TauriEventSink};

#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("noteimage", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                responder.respond(note_images::serve(&app, request.uri().path()));
            });
        })
        .on_page_load(|webview, payload| {
            // A reload replaces the JS session without destroying its native window.
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Started) {
                materials::outline::task::release_window(webview.label());
            }
        })
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                materials::study::save::release_window(window.label());
                materials::outline::task::release_window(window.label());
            }
        })
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            db::initialize_database(app.handle()).map_err(std::io::Error::other)?;

            let db_path = db::database_path(app.handle()).map_err(std::io::Error::other)?;
            materials::startup(&db_path).map_err(std::io::Error::other)?;
            let _=materials::study::checkpoint::cleanup(&db_path,false);
            let resource_dir = app.path().resource_dir().ok();
            let app_data_dir = app.path().app_data_dir().ok();
            #[cfg(debug_assertions)]
            let resource_dir = rag::model_dir::prefer_dev_resource_dir(
                resource_dir,
                app_data_dir.as_deref(),
                Some(std::path::Path::new(env!("CARGO_MANIFEST_DIR"))),
            );
            let credential_store: Arc<dyn CredentialStore> =
                Arc::new(SystemCredentialStore::new());
            let registry = Arc::new(
                EmbeddingEngineRegistry::new(resource_dir, app_data_dir).with_cloud(
                    Arc::clone(&credential_store),
                    Arc::new(UreqCloudHttpTransport::new()),
                ),
            );
            let assistant_service = assistant::service::AssistantService::new(
                db_path.clone(),
                Arc::clone(&registry),
                Arc::clone(&credential_store),
                Arc::new(assistant::transport::UreqChatTransport::new()),
                Arc::new(assistant::service::TauriAssistantEventSink::new(
                    app.handle().clone(),
                )),
            );
            let card_generation_service = assistant::card_generation::CardGenerationService::new(
                db_path.clone(),
                Arc::clone(&credential_store),
                Arc::new(assistant::transport::UreqChatTransport::new()),
                Arc::new(assistant::card_generation::TauriCardGenerationEventSink::new(
                    app.handle().clone(),
                )),
            );
            let sink = Arc::new(TauriEventSink::new(app.handle().clone()));
            let service =
                IndexService::new(db_path, registry, sink).map_err(std::io::Error::other)?;
            service
                .recover_after_startup()
                .map_err(std::io::Error::other)?;
            let _ = service.auto_increment_after_startup();
            app.manage(service);
            app.manage(assistant_service);
            app.manage(card_generation_service);

            let cloud_backup_service =
                commands::cloud_backup::initialize_cloud_backup_service(app.handle())
                    .map_err(std::io::Error::other)?;
            let scheduler_handle =
                cloud_backup::scheduler::SchedulerHandle::spawn(cloud_backup_service.clone());
            app.manage(cloud_backup_service);
            app.manage(scheduler_handle);

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            greet,
            note_images::save_note_image,
            note_images::import_note_image,
            materials::prepare_material_import,
            materials::commit_material_import,
            materials::cancel_material_import,
            materials::list_materials,
            materials::read_material,
            materials::manage_material,
            materials::archive::material_cloud_policy,
            materials::convert::office_converter_status,
            materials::outline::task::preview_pdf_outline,
            materials::outline::task::get_pdf_outline_batch,
            materials::outline::task::get_pdf_outline_status,
            materials::outline::task::split_pdf_outline_batch,
            materials::outline::task::cancel_pdf_outline,
            materials::outline::task::run_pdf_outline_step,
            materials::outline::storage::get_pdf_outline,
            materials::outline::storage::save_pdf_outline,
            materials::outline::storage::restore_pdf_outline,
            materials::study::budget::inspect_study_model,
            materials::study::execute::preview_full_study,
            materials::study::execute::get_material_study_batch,
            materials::study::execute::split_material_study_batch,
            materials::study::execute::get_material_study_status,
            materials::study::execute::run_material_study_step,
            materials::study::execute::drop_material_study,
            materials::study::checkpoint::list_material_study_checkpoints,
            materials::study::checkpoint::delete_material_study_checkpoint,
            materials::study::checkpoint::resume_material_study,
            materials::study::preview_material_study,
            materials::study::generate_material_study,
            materials::study::save::study_save_context,
            materials::study::save::study_save_notes,
            materials::study::save::preview_study_knowledge_save,
            materials::study::save::apply_study_knowledge_save,
            materials::study::save::study_save_receipt,
            materials::study::save::release_study_save,
            materials::structure::apply_material_structure,
            materials::jobs::cancel_material_job,
            materials::ocr::recognize_material_page,
            materials::ocr::get_material_ocr,
            materials::reading::get_material_reading_state,
            materials::reading::save_material_progress,
            materials::reading::add_material_bookmark,
            materials::reading::delete_material_bookmark,
            materials::reading::index_material_sections,
            materials::reading::clear_material_sections,
            materials::reading::get_material_note_draft,
            materials::reading::save_material_note_draft,
            materials::links::get_material_links,
            materials::links::add_material_link,
            materials::links::remove_material_link,
            materials::links::list_point_materials,
            materials::links::get_material_move_impact,
            materials::links::get_knowledge_point_move_impact,
            materials::links::get_material_tags,
            materials::links::attach_material_tag,
            materials::links::detach_material_tag,
            materials::links::list_material_excerpts,
            materials::links::add_material_excerpt,
            materials::links::remove_material_excerpt,
            materials::links::resolve_material_reference,
            commands::assistant::list_chat_conversations,
            commands::assistant::get_chat_conversation,
            commands::assistant::rename_chat_conversation,
            commands::assistant::delete_chat_conversation,
            commands::assistant::start_chat_run,
            commands::assistant::cancel_chat_run,
            commands::assistant::apply_chat_action,
            commands::assistant::reject_chat_action,
            commands::assistant::undo_chat_action,
            commands::ai_cards::start_ai_card_generation,
            commands::ai_cards::cancel_ai_card_generation,
            commands::ai_cards::get_ai_card_proposal,
            commands::ai_cards::apply_ai_card_proposal,
            commands::ai_cards::reject_ai_card_proposal,
            commands::ai_cards::undo_ai_card_proposal,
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
            commands::note::list_point_notes,
            commands::note::create_independent_note,
            commands::note::check_note_creation,
            commands::note::save_note,
            commands::note::delete_note,
            commands::note_history::list_note_versions,
            commands::note_history::get_note_version,
            commands::note_history::create_note_version,
            commands::note_history::restore_note_version,
            commands::note_trash::list_trash_notes,
            commands::note_trash::restore_note_from_trash,
            commands::note_trash::purge_note_from_trash,
            commands::note_trash::empty_trash,
            commands::note_trash::get_trash_settings,
            commands::note_trash::update_trash_settings,
            commands::trash_subtree::list_trash_subtrees,
            commands::trash_subtree::get_trash_subtree_restore_preview,
            commands::trash_subtree::restore_trash_subtree,
            commands::trash_subtree::purge_trash_subtree,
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
            commands::cloud_backup::get_cloud_backup_config,
            commands::cloud_backup::save_cloud_backup_config,
            commands::cloud_backup::delete_cloud_backup_config,
            commands::cloud_backup::set_cloud_backup_secret,
            commands::cloud_backup::clear_cloud_backup_secret,
            commands::cloud_backup::get_cloud_backup_status,
            commands::cloud_backup::test_cloud_backup_connection,
            commands::cloud_backup::run_cloud_backup_now,
            commands::cloud_backup::cancel_cloud_backup,
            commands::cloud_backup::list_remote_cloud_backups,
            commands::cloud_backup::restore_from_cloud_backup,
            commands::cloud_backup::delete_remote_cloud_backup,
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
            commands::review::preview_note_cards,
            commands::review::get_note_review_summary,
            commands::review::get_review_overview,
            commands::review::get_review_queue,
            commands::review::get_course_mastery,
            commands::review::get_point_mastery_detail,
            commands::review::preview_review,
            commands::review::submit_review,
            commands::review::get_review_settings,
            commands::review::update_review_settings,
            commands::review::list_review_cards,
            commands::review::resync_review_cards,
            commands::review::get_orphan_retention_days,
            commands::review::update_orphan_retention_days,
            commands::review::purge_orphaned_review_cards,
            commands::review::get_review_stats,
            commands::review::undo_last_review,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|app_handle, event| {
        if matches!(
            event,
            tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit
        ) {
            if let Some(scheduler) =
                app_handle.try_state::<cloud_backup::scheduler::SchedulerHandle>()
            {
                scheduler.stop();
            }
        }
    });
}
