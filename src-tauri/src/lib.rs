mod activity;
pub mod audio;
mod captcha;
#[cfg(test)]
mod command_permissions;
mod commands;
#[cfg(all(target_os = "macos", debug_assertions))]
mod devshot;
mod diag;
pub mod error;
#[cfg(desktop)]
mod hotkey;
pub mod kook;
pub mod oopz;
#[cfg(windows)]
mod pipsize;
pub mod platform;
pub mod share;
pub mod storage;
mod theme;
pub mod updater;
pub mod voice;
mod websocket;
mod window_state;
#[cfg(windows)]
mod winfocus;

use std::sync::Mutex;

use commands::{AppState, VoiceState};

#[cfg(all(test, target_os = "windows", target_env = "msvc"))]
#[unsafe(link_section = ".drectve")]
#[used]
static TEST_MANIFEST_DEPENDENCY: [u8; 168] = *b" /MANIFESTDEPENDENCY:\"type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'\" ";

fn data_dir_arg() -> Option<std::path::PathBuf> {
    let mut args = std::env::args().skip(1);
    let mut found = None;
    while let Some(a) = args.next() {
        if let Some(v) = a.strip_prefix("--data-dir=") {
            found = Some(v.to_owned());
        } else if a == "--data-dir" {
            found = args.next();
        }
    }
    let dir = found
        .or_else(|| std::env::var("CDAPP_DATA_DIR").ok())
        .filter(|s| !s.is_empty())?;
    let path = std::path::PathBuf::from(dir);
    if path.is_absolute() {
        Some(path)
    } else {
        std::env::current_dir().ok().map(|c| c.join(path))
    }
}

fn log_plugin<R: tauri::Runtime>(
    data_dir: Option<&std::path::Path>,
) -> tauri::plugin::TauriPlugin<R> {
    use tauri_plugin_log::{RotationStrategy, Target, TargetKind, TimezoneStrategy};
    let level = diag::resolved_log_level();
    let file = match data_dir {
        Some(dir) if cfg!(debug_assertions) => TargetKind::Folder {
            path: dir.join("logs"),
            file_name: None,
        },
        _ => TargetKind::LogDir { file_name: None },
    };
    let mut targets = vec![Target::new(file)];
    if cfg!(debug_assertions) {
        targets.push(Target::new(TargetKind::Stdout));
    }
    tauri_plugin_log::Builder::new()
        .targets(targets)
        .level(log::LevelFilter::Warn)
        .level_for("cdapp_lib", level)
        .level_for("app", level)
        .level_for(
            "tauri_plugin_updater::updater",
            if cfg!(windows) && level <= log::LevelFilter::Info {
                log::LevelFilter::Off
            } else {
                log::LevelFilter::Error
            },
        )
        .level_for("webrtc::peer_connection::driver", log::LevelFilter::Off)
        .level_for("rtc_mdns", log::LevelFilter::Off)
        .level_for("rtc_dtls::config", log::LevelFilter::Error)
        .max_file_size(2_000_000)
        .rotation_strategy(RotationStrategy::KeepSome(5))
        .timezone_strategy(TimezoneStrategy::UseLocal)
        .format(|out, message, record| {
            let now = TimezoneStrategy::UseLocal.get_now();
            let target = record
                .target()
                .strip_prefix("cdapp_lib::")
                .unwrap_or(record.target());
            let clean = diag::sanitize_text(&message.to_string());
            out.finish(format_args!(
                "[{}][{:02}:{:02}:{:02}.{:03}][{}][{}] {clean}",
                now.date(),
                now.hour(),
                now.minute(),
                now.second(),
                now.millisecond(),
                record.level(),
                target
            ));
        })
        .build()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
fn prevent_default<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    use tauri_plugin_prevent_default::Flags;
    let builder = tauri_plugin_prevent_default::Builder::new()
        .with_flags(Flags::debug().difference(Flags::FOCUS_MOVE));
    #[cfg(windows)]
    let builder = builder.platform(
        tauri_plugin_prevent_default::PlatformOptions::new()
            .browser_accelerator_keys(cfg!(debug_assertions))
            .default_context_menus(cfg!(debug_assertions)),
    );
    builder.build()
}

/// # Panics
///
/// 应用初始化失败时触发。
#[allow(clippy::too_many_lines)]
pub fn run() {
    let cli_dir = data_dir_arg();
    let builder = kook::captcha_window::protocol(tauri::Builder::default());
    let builder = oopz::captcha::protocol(kook::emoji_cache::protocol(builder))
        .plugin(log_plugin(cli_dir.as_deref()))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(prevent_default());
    #[cfg(windows)]
    let builder = share::volc_player::protocol(builder);
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .on_page_load(|webview, payload| {
            if webview.label() == "main"
                && payload.event() == tauri::webview::PageLoadEvent::Started
            {
                use tauri::Manager;
                hotkey::on_page_load(webview.app_handle());
            }
        });
    builder
        .setup(move |app| {
            use tauri::Manager;
            diag::install_panic_log();
            let mut startup = diag::Operation::start("启动", "初始化数据目录");
            let has_cli_dir = cli_dir.is_some();
            if let Some(dir) = cli_dir {
                let fixed = dir.join("fixed");
                storage::init(&fixed, &dir.join("data"), &fixed);
            } else {
                let config = app
                    .path()
                    .app_config_dir()
                    .inspect_err(|e| startup.fail(e))?;
                let data = app.path().app_data_dir().inspect_err(|e| startup.fail(e))?;
                // TEMPORARY (0.1.0): remove in next revision along with storage/legacy_id.rs
                storage::migrate_legacy_identifier(&config, &data);
                storage::init(&config, &data, &data);
            }
            startup.step("加载主题和音频设置");
            theme::init(app.handle());
            diag::env::log_startup_env(app.handle(), has_cli_dir);
            activity::init(app.handle());
            let slot = commands::VoiceSlot::from_prefs(&audio::store::load());
            commands::watch_denoise(app.handle(), &slot.denoise);
            app.manage(VoiceState(tokio::sync::Mutex::new(slot)));
            #[cfg(windows)]
            app.manage(commands::ShareState::default());
            #[cfg(windows)]
            app.manage(commands::WatchState::default());
            #[cfg(windows)]
            app.manage(commands::PipState::default());
            app.manage(updater::UpdaterState::new(
                app.package_info().version.to_string(),
            ));
            let handle = app.handle().clone();
            audio::watch::start(move |input, output| {
                use tauri::Emitter;
                if let Err(e) = handle.emit(
                    "audio://devices",
                    serde_json::json!({ "input": input, "output": output }),
                ) {
                    log::warn!("发送音频设备变更事件失败：{e}");
                }
            });
            #[cfg(all(target_os = "macos", debug_assertions))]
            devshot::init(app.handle());
            startup.step("初始化窗口和快捷键");
            if let Some(window) = app.get_webview_window("main") {
                #[cfg(windows)]
                winfocus::init(&window);
                window_state::init(&window);
            }
            #[cfg(desktop)]
            {
                let mut handlers = hotkey::Handlers::default();
                for action in hotkey::FORWARDED {
                    handlers.on(action, hotkey::forward);
                }
                for action in hotkey::HELD {
                    handlers.on(action, |app, action, down| {
                        if !down {
                            commands::close_talk(app);
                        }
                        hotkey::forward_held(app, action, down);
                    });
                }
                hotkey::init(app.handle(), handlers);
            }
            startup.finish("主窗口已初始化");
            Ok(())
        })
        .manage(Mutex::new(AppState::default()))
        .manage(oopz::captcha::OopzCaptchaState::default())
        .manage(commands::PhoneLogin::default())
        .invoke_handler(tauri::generate_handler![
            commands::restore_session,
            commands::oopz_restore_session,
            commands::oopz_send_sms,
            commands::oopz_login_sms,
            commands::oopz_login_password,
            commands::oopz_logout,
            commands::set_active_platform,
            commands::storage_info,
            commands::theme_preferences,
            commands::set_theme_mode,
            commands::activity_prefs,
            commands::set_activity_prefs,
            commands::activity_status,
            commands::activity_running_processes,
            commands::activity_custom_games,
            commands::activity_save_custom_game,
            commands::activity_set_custom_game_hidden,
            commands::activity_delete_custom_game,
            commands::storage_relocate,
            commands::storage_switch,
            commands::update_status,
            commands::update_set_channel,
            commands::update_check,
            commands::update_install,
            commands::account_state,
            commands::set_account_state,
            commands::rail_order,
            commands::set_rail_order,
            commands::restart,
            commands::sayings,
            commands::sound_sync,
            commands::denoise_sync,
            commands::kook_agora_region,
            commands::set_kook_agora_region,
            commands::share_sdk_sync,
            commands::share_telemetry,
            #[cfg(windows)]
            commands::share_preview_open,
            #[cfg(windows)]
            commands::share_preview_close,
            #[cfg(windows)]
            commands::share_sources,
            #[cfg(windows)]
            commands::share_thumbnail,
            #[cfg(windows)]
            commands::share_start,
            #[cfg(windows)]
            commands::share_stop,
            #[cfg(windows)]
            commands::share_update,
            #[cfg(windows)]
            commands::watch_start,
            #[cfg(windows)]
            commands::watch_player_event,
            #[cfg(windows)]
            commands::watch_stop,
            #[cfg(windows)]
            commands::watch_key_frame,
            #[cfg(windows)]
            commands::watch_volume,
            #[cfg(windows)]
            commands::watch_redirect,
            #[cfg(windows)]
            commands::watch_pip_open,
            #[cfg(windows)]
            commands::watch_pip_ratio,
            #[cfg(windows)]
            commands::watch_pip_current,
            #[cfg(windows)]
            commands::watch_pip_close,
            commands::effect_play,
            commands::effect_play_item,
            commands::set_effect_volume,
            commands::set_effect_enabled,
            commands::login_qr_code,
            commands::login_qr_poll,
            commands::login_qr_confirm,
            commands::login_qr_cancel,
            commands::kook_send_sms,
            commands::kook_login_sms,
            commands::kook_login_password,
            commands::kook_open_policy,
            commands::logout,
            commands::me,
            commands::guilds,
            commands::guild_folders,
            commands::sort_guilds,
            commands::update_guild_folder,
            commands::channels,
            commands::activate_guild,
            commands::guild_access,
            commands::channel_guild,
            commands::kook_channel_create,
            commands::kook_channel_detail,
            commands::kook_channel_update,
            commands::kook_channel_sort,
            commands::kook_channel_delete,
            commands::kook_channel_perms_get,
            commands::kook_channel_role_create,
            commands::kook_channel_role_update,
            commands::kook_channel_role_delete,
            commands::kook_channel_role_sync,
            commands::kook_member_search,
            commands::oopz_group_create,
            commands::oopz_group_rename,
            commands::oopz_group_delete,
            commands::oopz_group_drag,
            commands::oopz_channel_create,
            commands::oopz_channel_copy,
            commands::oopz_channel_delete,
            commands::oopz_channel_drag,
            commands::oopz_channel_drags_batch,
            commands::oopz_channel_setting_get,
            commands::oopz_channel_setting_edit,
            commands::oopz_private_member_search,
            commands::kook_invite_defaults,
            commands::kook_invite_create,
            commands::kook_invitable_guilds,
            commands::kook_invite_send,
            commands::kook_invite_list,
            commands::kook_invite_invitees,
            commands::kook_invite_delete,
            commands::kook_invite_preview,
            commands::kook_invite_accept,
            commands::oopz_invite_generate,
            commands::oopz_friends,
            commands::oopz_invite_detail,
            commands::oopz_invite_accept,
            commands::emojis,
            commands::members,
            commands::user_profile,
            commands::subscribe_members,
            commands::messages,
            commands::messages_after,
            commands::locate_message,
            commands::send_message,
            commands::update_message,
            commands::delete_message,
            commands::reaction,
            commands::mark_read,
            commands::unread,
            commands::conversations,
            commands::dm_chats,
            commands::open_dm,
            commands::dm_messages,
            commands::mark_dm_read,
            commands::send_direct,
            commands::update_dm_message,
            commands::delete_dm_message,
            commands::dm_reaction,
            commands::upload,
            commands::upload_cancel,
            commands::gateway_start,
            commands::gateway_reconnect,
            commands::gateway_stop,
            commands::client_log,
            commands::voice_join,
            commands::voice_leave,
            commands::voice_wake,
            commands::golive_allowed,
            commands::voice_set_mic,
            commands::audio_inputs,
            commands::set_audio_input,
            commands::voice_set_deafen,
            commands::audio_outputs,
            commands::set_audio_output,
            commands::voice_set_volume,
            commands::voice_set_peer_denoise,
            commands::guild_mute,
            commands::guild_mutes,
            commands::voice_kick,
            commands::voice_move,
            commands::guild_kick,
            commands::guild_ban,
            commands::voice_set_master,
            commands::mic_test,
            commands::voice_set_gain,
            commands::voice_set_denoise,
            commands::audio_prefs,
            commands::set_voice_switches,
            commands::voice_set_input_mode,
            commands::voice_set_talk,
            #[cfg(desktop)]
            commands::hotkey_list,
            #[cfg(desktop)]
            commands::hotkey_bind,
            #[cfg(desktop)]
            commands::hotkey_reload,
            #[cfg(desktop)]
            commands::hotkey_suspend,
            #[cfg(desktop)]
            commands::hotkey_held,
        ])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                #[cfg(desktop)]
                hotkey::shutdown(app);
                tauri::async_runtime::block_on(async {
                    tokio::join!(commands::stop_share(app), activity::shutdown(app));
                });
            }
        });
}
