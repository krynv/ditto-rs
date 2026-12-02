// Release builds on Windows should not open a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod balloon;
mod capture;
mod cli;
mod clip_data;
mod clip_order;
mod clip_tools;
mod clip_formats;
mod clip_tooltip;
mod commands;
mod copy_buffers;
mod copy_paste;
mod compare;
mod custom_formats;
mod hotkey_extras;
mod dragging;
mod database;
mod external_edit;
mod hotkeys;
mod i18n;
mod image_text;
mod import_export;
mod last_ten;
mod network;
mod paste;
mod paths;
mod popup;
mod qr;
mod remote_files;
mod scripts;
mod shell;
mod snapping;
mod state;
mod tray;
mod viewer;
mod web_view;
mod window_look;

use ditto_core::settings::Settings;
use tauri::Manager;
use tauri_plugin_autostart::MacosLauncher;

use crate::cli::Command;
use crate::paths::Paths;
use crate::state::AppState;

fn main() {
    ditto_core::transform::set_clock(ditto_platform::datetime::now);
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .format_timestamp_millis()
        .init();
    // Not `args`, which panics for a file name that is not valid Unicode.
    let args: Vec<String> = std::env::args_os().skip(1).map(|arg| arg.to_string_lossy().into_owned()).collect();
    let paths = Paths::resolve();
    match cli::parse(&args) {
        // Always start through Tauri: if Ditto-RS is already running, the single-instance
        // plugin forwards these flags to it and this process exits. As Ditto, a start opens no
        // window (the start-up message says where it is): only --show does.
        Ok(Command::Gui { show, options, background: _, quit, zoom, switch }) => run_gui(paths, show, options, quit, zoom, switch),
        // A file of exported clips goes to the clipboard, which it has to be there for: the app
        // is the one that holds it, so if it is not running it starts, in the tray.
        Ok(Command::Open(file)) => {
            import_export::open_when_started(file);
            run_gui(paths, false, false, false, None, None)
        }
        Ok(cmd) => std::process::exit(cli::run(cmd, &paths)),
        Err(e) => {
            ditto_platform::attach_parent_console();
            eprintln!("{e}");
            std::process::exit(2);
        }
    }
}

fn load_settings(paths: &Paths) -> Settings {
    let first_run = !paths.settings.exists();
    let mut settings = Settings::load(&paths.settings);
    if first_run {
        // A portable copy keeps fewer clips, as Ditto's portable build does.
        settings = paths.fresh_settings();
        if let Err(e) = settings.save(&paths.settings) {
            log::warn!("could not write {}: {e}", paths.settings.display());
        }
    }
    settings
}

fn run_gui(paths: Paths, show_on_start: bool, open_options: bool, quit: bool, zoom: Option<u32>, switch: Option<cli::Switch>) {
    let settings = load_settings(&paths);
    let (store, database) = database::open_at_start(&paths);
    let state = AppState::new(paths, store, settings);

    tauri::Builder::default()
        // Must be the first plugin: a second launch forwards its arguments and exits.
        .plugin(tauri_plugin_single_instance::init(|app, argv, cwd| {
            if !import_export::forwarded(app, &argv, &cwd) {
                cli::handle_forwarded(app, &argv)
            }
        }))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--background"])))
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .manage(database)
        .invoke_handler(tauri::generate_handler![
            commands::list_clips,
            commands::clip_details,
            commands::clip_thumbnail,
            commands::clip_row,
            commands::paste_clips,
            commands::copy_clips,
            commands::text_transforms,
            commands::delete_clips,
            commands::update_clip_text,
            commands::clip_to_edit,
            commands::set_editing,
            commands::system_fonts,
            commands::update_clip_rich,
            commands::new_clip,
            commands::update_clip_properties,
            commands::set_sticky,
            commands::move_clip,
            commands::list_groups,
            commands::create_group,
            commands::rename_group,
            commands::delete_group,
            commands::move_to_group,
            commands::get_settings,
            commands::save_settings,
            commands::reset_settings,
            commands::app_info,
            commands::stats,
            commands::compact_database,
            clip_order::reset_clip_order,
            database::backup_database,
            database::restore_database,
            database::database_look,
            database::database_resolve,
            database::database_move,
            database::database_browse,
            database::more_stats,
            database::reset_trip,
            database::remove_all,
            clip_formats::clip_format_md5,
            clip_formats::delete_clip_formats,
            external_edit::edit_clips,
            external_edit::edit_new_clip,
            external_edit::pick_program,
            viewer::viewer_show,
            viewer::viewer_fit,
            viewer::viewer_shown,
            viewer::viewer_rtf,
            viewer::viewer_toggle_on_top,
            viewer::viewer_ask,
            viewer::viewer_find,
            viewer::viewer_hide,
            commands::clear_history,
            commands::import_ditto_database,
            commands::save_clip_to_file,
            commands::hide_popup,
            commands::open_settings,
            commands::context_menu_opening,
            commands::suspend_hotkeys,
            commands::image_text_status,
            commands::set_ui_zoom,
            commands::set_capture_paused,
            commands::toggle_keep_open,
            commands::save_current_clipboard,
            commands::request_paste_permission,
            commands::quit,
            import_export::import_clips,
            import_export::export_clips,
            qr::qr_code,
            qr::qr_copy_image,
            qr::qr_save_image,
            copy_buffers::copy_buffer_put_clip,
            copy_paste::copy_paste_pick_sound,
            i18n::list_languages,
            i18n::language_catalogue,
            compare::compare_clips,
            compare::compare_result,
            compare::compare_close,
            compare::compare_pick_diff_app,
            network::network_status,
            network::network_send,
            network::network_clear_send_to_list,
            remote_files::remote_files_view,
            remote_files::remote_files_cancel,
            scripts::test_script,
            scripts::check_script,
            scripts::script_status,
            scripts::script_reference,
            custom_formats::custom_format_choices,
            custom_formats::custom_format_check,
            hotkey_extras::window_hotkeys,
            hotkey_extras::group_properties,
            hotkey_extras::set_group_properties,
            hotkey_extras::hotkeys_let_go,
            hotkey_extras::global_hotkeys_show,
            hotkey_extras::global_hotkeys_list,
            hotkey_extras::global_hotkeys_close,
            clip_tools::import_file_contents,
            clip_tools::toggle_last_group,
            clip_tools::clip_position,
            clip_tools::past_searches,
            clip_tools::remember_search,
            clip_tools::forget_searches,
            clip_tools::set_drag_file_name,
            dragging::drag_clips,
            clip_tooltip::format_dates,
            last_ten::window_group,
            clip_data::clip_data_open,
            clip_data::clip_data_close,
            clip_data::clip_data_items,
            clip_data::clip_data_item,
            clip_data::clip_data_delete,
            clip_data::clip_data_save,
            clip_data::clip_data_compact,
            clip_data::clip_data_properties,
            window_look::window_themes,
            window_look::window_theme,
            window_look::preview_theme,
            window_look::roll_window,
            shell::open_help,
            balloon::balloon_message,
            balloon::balloon_fit,
            balloon::balloon_hover,
            balloon::balloon_clicked,
            balloon::balloon_close,
        ])
        .setup(move |app| {
            if quit || switch.is_some_and(shell::needs_a_running_instance) {
                // `--quit`, and most of Ditto's switches, with no instance running: nothing to do.
                app.handle().exit(0);
                return Ok(());
            }
            // Logged here, not at startup: a second launch that only forwards its arguments to
            // the running instance never gets this far.
            log::info!("data folder: {}", app.state::<AppState>().paths.data_dir.display());
            // A tray utility: no Dock icon, no app menu bar on macOS.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let handle = app.handle().clone();
            scripts::init(&handle);
            copy_paste::init(&handle);
            i18n::init(&handle);
            window_look::init(&handle);
            popup::create_popup(&handle)?;
            if let Some(percent) = zoom {
                // `--zoom` on the launch that starts the app.
                if let Err(e) = commands::set_ui_zoom(handle.clone(), percent) {
                    log::warn!("could not set the interface size: {e}");
                }
            }
            hotkey_extras::init(&handle);
            shell::start(&handle, switch);
            tray::create(&handle)?;
            if let Err(e) = hotkeys::init(&handle) {
                log::error!("global hotkeys are unavailable: {e}");
            }
            if let Err(e) = copy_buffers::init(&handle) {
                log::error!("copy buffers are unavailable: {e}");
            }
            hotkeys::register_all(&handle);
            if let Err(e) = capture::start(&handle) {
                log::error!("clipboard monitoring is unavailable: {e}");
            }
            if let Err(e) = image_text::start(&handle) {
                log::error!("text in images will not be searchable: {e}");
            }
            compare::init(&handle);
            network::init(&handle);
            remote_files::init(&handle);
            clip_tools::init(&handle);
            clip_data::init(&handle);
            commands::autostart_at_start(&handle);
            if open_options {
                popup::open_settings(&handle);
            } else if show_on_start {
                popup::show(&handle);
            }
            import_export::init(&handle);
            viewer::init(&handle);
            external_edit::init(&handle);
            database::init(&handle);
            shell::init(&handle);
            Ok(())
        })
        .on_window_event(popup::on_window_event)
        .build(tauri::generate_context!())
        .expect("error while building the Ditto-RS application")
        .run(|app, event| {
            remote_files::on_run_event(app, &event);
            clip_tools::on_run_event(&event);
            // Stay in the tray when the options window closes; exit only via "Exit".
            if let tauri::RunEvent::ExitRequested { api, code: None, .. } = event {
                api.prevent_exit();
            }
        });
}
