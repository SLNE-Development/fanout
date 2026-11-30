// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod claude;
mod error;
mod generated;
mod hub;
mod localai;
mod media;
mod session;
mod synth;
mod transcribe;

fn main() {
    let state = hub::AppState::new().expect("HTTP-Client konnte nicht erstellt werden");
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(state)
        .manage(engine::EngineState::default())
        .invoke_handler(tauri::generate_handler![
            hub::hub_probe,
            hub::login,
            hub::logout,
            hub::session,
            hub::api,
            hub::api_bytes,
            hub::upload,
            hub::cancel_upload,
            hub::save_download,
            hub::cache_media,
            hub::register_local_file,
            hub::file_size,
            engine::engine_settings,
            engine::engine_save_settings,
            engine::engine_allow_file,
            engine::engine_paths,
            engine::engine_cancel,
            media::ffmpeg_status,
            media::ffmpeg_download,
            media::media_probe,
            media::media_analyze,
            media::media_frames,
            media::media_render,
            media::media_render_preview,
            transcribe::whisper_models,
            transcribe::whisper_download,
            transcribe::whisper_delete,
            transcribe::transcribe_media,
            transcribe::transcript_export,
            transcribe::transcript_export_file,
            transcribe::transcript_cut_suggestions,
            transcribe::font_family_name,
            transcribe::write_text_file,
            localai::localai_health,
            localai::localai_models,
            localai::localai_caption,
            localai::localai_title_variants,
            localai::localai_chapters,
            localai::localai_classify_comments,
            localai::localai_highlights,
            localai::localai_broll_keywords,
            claude::claude_setup_status,
            claude::claude_desktop_install,
            synth::synth_presets, synth::synth_instantiate, synth::synth_check, synth::synth_convert, synth::synth_render, synth::synth_beat_grid, synth::synth_sfx, synth::synth_docs, synth::clip_sharpness,
            generated::save_generated_image,
            generated::export_generated_image,
        ])
        .run(tauri::generate_context!())
        .expect("Fanout Studio konnte nicht gestartet werden");
}
