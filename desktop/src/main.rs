// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod i18n;
mod icon;
mod local;
mod notify;
mod poll;
mod state;
mod status;
mod toast;
mod tray;
mod update;
mod window;

use std::sync::atomic::Ordering;

use serde::Serialize;
use tauri::{AppHandle, Manager, State, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as _};
use tauri_plugin_opener::OpenerExt as _;

use crate::config::Config;
use crate::state::{lock, Shared};
use crate::status::Snapshot;

#[derive(Serialize)]
struct ConfigView {
    address: String,
    has_password: bool,
    autostart: bool,
    notify_calls: bool,
    notify_sms: bool,
    notify_summary: bool,
}

#[tauri::command]
fn get_snapshot(state: State<'_, Shared>) -> Snapshot {
    lock(&state.snapshot).clone()
}

#[tauri::command]
fn get_config(state: State<'_, Shared>) -> ConfigView {
    let cfg = lock(&state.config).clone();
    ConfigView {
        address: cfg.address,
        has_password: lock(&state.password).is_some(),
        autostart: cfg.autostart,
        notify_calls: cfg.notify_calls,
        notify_sms: cfg.notify_sms,
        notify_summary: cfg.notify_summary,
    }
}

#[tauri::command(rename_all = "snake_case")]
async fn save_config(
    app: AppHandle,
    state: State<'_, Shared>,
    address: String,
    password: Option<String>,
    clear_password: bool,
    autostart: bool,
    notify_calls: bool,
    notify_sms: bool,
    notify_summary: bool,
) -> Result<(), String> {
    let address = address.trim();
    let address = if address.is_empty() {
        String::new()
    } else {
        status::normalize_address(address).ok_or_else(|| "addr".to_string())?
    };

    // Save what can be saved first, then report the first thing that failed:
    // a keychain or login-item problem must not throw away the other settings.
    let mut failed: Option<&'static str> = None;

    let launcher = app.autolaunch();
    let result = if autostart { launcher.enable() } else { launcher.disable() };
    let autostart_on = autostart && result.is_ok();
    if autostart && !autostart_on {
        failed = Some("autostart");
    }

    let (opened_console, agent_path, legacy_ok) = {
        let old = lock(&state.config);
        (old.opened_console, old.agent_path.clone(), old.legacy_ok.clone())
    };
    // Saved here with the address in view: the owner's own address, the password may go there.
    let cfg = Config {
        address,
        autostart: autostart_on,
        notify_calls,
        notify_sms,
        notify_summary,
        opened_console,
        agent_path,
        address_typed: true,
        legacy_ok,
    };
    if config::save(&app, &cfg).is_err() {
        failed = failed.or(Some("config"));
    }
    *lock(&state.config) = cfg;

    if clear_password {
        let deleted = tauri::async_runtime::spawn_blocking(config::delete_password).await;
        if !matches!(deleted, Ok(Ok(()))) {
            failed = failed.or(Some("keychain"));
        }
        *lock(&state.password) = None;
    }
    if let Some(p) = password.filter(|p| !p.is_empty()) {
        let to_store = p.clone();
        let stored = tauri::async_runtime::spawn_blocking(move || config::store_password(&to_store)).await;
        if !matches!(stored, Ok(Ok(()))) {
            failed = failed.or(Some("keychain"));
        }
        // Used until the program closes even when the keychain refused it.
        *lock(&state.password) = Some(p);
    }

    state.reset.store(true, Ordering::SeqCst);
    state.notify.notify_one();
    match failed {
        Some(code) => Err(code.to_string()),
        None => Ok(()),
    }
}

/// Saves the address Bageo was found at, after the user pressed "Connect". `address` must
/// be the one the window showed. The password does not go there yet: only once the owner
/// saves it under Settings (a name on the network that anyone could claim).
#[tauri::command(rename_all = "snake_case")]
fn confirm_address(app: AppHandle, state: State<'_, Shared>, address: String) -> Result<(), String> {
    let wanted = status::normalize_address(&address).ok_or_else(|| "addr".to_string())?;
    let candidate = lock(&state.snapshot).candidate.clone();
    let same = |a: &str| status::normalize_address(a).map(|n| n.to_lowercase());
    if candidate.is_empty() || same(&candidate) != same(&wanted) {
        return Err("changed".to_string());
    }
    let cfg = {
        let mut cfg = lock(&state.config);
        cfg.address = wanted;
        cfg.address_typed = false;
        cfg.clone()
    };
    let saved = config::save(&app, &cfg);
    state.reset.store(true, Ordering::SeqCst);
    state.notify.notify_one();
    saved
}

/// The owner said an older Bageo (from before sign-ins) at `address` may get the password
/// with every request. `address` must be the one the window asked about.
#[tauri::command(rename_all = "snake_case")]
fn allow_legacy(app: AppHandle, state: State<'_, Shared>, address: String) -> Result<(), String> {
    let asked = lock(&state.snapshot).legacy_ask.clone();
    let same = |a: &str| status::normalize_address(a).map(|n| n.to_lowercase());
    if asked.is_empty() || same(&asked) != same(&address) {
        return Err("changed".to_string());
    }
    let cfg = {
        let mut cfg = lock(&state.config);
        cfg.legacy_ok = status::normalize_address(&asked).unwrap_or_default();
        cfg.clone()
    };
    let saved = config::save(&app, &cfg);
    state.reset.store(true, Ordering::SeqCst);
    state.notify.notify_one();
    saved
}

/// Sets the first console password of the Bageo next to this program (it has none yet),
/// with the setup code from its data folder, and keeps the password in the keychain.
#[tauri::command(rename_all = "snake_case")]
async fn set_first_password(state: State<'_, Shared>, password: String) -> Result<(), String> {
    let password = password.trim().to_string();
    if password.chars().count() < 8 {
        return Err("short".to_string());
    }
    let local = state.local.as_ref().ok_or_else(|| "no_local".to_string())?;
    let code = local.setup_code().ok_or_else(|| "no_code".to_string())?;
    poll::set_first_password(&local.base, &password, &code).await?;
    let to_store = password.clone();
    // The password is set in Bageo now; when the keychain refuses it, it is kept
    // until this program closes (then asked for under Settings).
    let _ = tauri::async_runtime::spawn_blocking(move || config::store_password(&to_store)).await;
    *lock(&state.password) = Some(password);
    state.reset.store(true, Ordering::SeqCst);
    state.notify.notify_one();
    Ok(())
}

/// Opens the console in the default browser, then hides the window. Does nothing without an address.
pub fn launch_console(app: &AppHandle) {
    let shared = app.state::<Shared>();
    let snap = lock(&shared.snapshot).clone();
    if snap.address.is_empty() {
        return;
    }
    // While Bageo has no console password yet, with the setup code filled in.
    let _ = app.opener().open_url(poll::console_url(&shared, &snap), None::<&str>);
    window::hide(app);
}

#[tauri::command]
fn open_console(app: AppHandle) {
    launch_console(&app);
}

#[tauri::command]
fn toast_get(state: State<'_, Shared>) -> Option<notify::ToastData> {
    lock(&state.toast).data()
}

/// Opens the notification's link (or the console when it has none), then closes the notification.
#[tauri::command]
async fn toast_open(app: AppHandle) {
    let shared = app.state::<Shared>();
    let url = lock(&shared.toast).current.as_ref().map(|n| n.url.clone()).unwrap_or_default();
    let target = if url.is_empty() { lock(&shared.snapshot).address.clone() } else { url };
    if status::is_web_url(&target) {
        let _ = app.opener().open_url(target, None::<&str>);
    }
    toast::close(&app);
}

#[tauri::command]
async fn toast_close(app: AppHandle) {
    toast::close(&app);
}

#[tauri::command]
fn refresh(state: State<'_, Shared>) {
    state.notify.notify_one();
}

#[tauri::command]
fn hide(app: AppHandle) {
    window::hide(&app);
}

/// Quits. When this program started Bageo, Bageo is stopped first.
pub fn quit_app(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        local::stop(&app);
        app.exit(0);
    });
}

#[tauri::command]
fn quit(app: AppHandle) {
    quit_app(&app);
}

/// Downloads the Android tools into the program folder. Progress shows in the snapshot's `adb` field.
#[tauri::command]
fn install_adb(app: AppHandle) {
    tauri::async_runtime::spawn(local::install_adb(app));
}

#[tauri::command]
fn fit(app: AppHandle, height: f64) {
    window::fit(&app, height);
}

#[tauri::command]
fn get_extra_i18n() -> Option<(String, std::collections::HashMap<String, String>)> {
    i18n::get_extra()
}

/// Passed by the Windows installer's "set the console password" choice.
const SET_PASSWORD_ARG: &str = "--set-password";

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            window::show(app, None);
        }))
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, None))
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            get_config,
            save_config,
            confirm_address,
            allow_legacy,
            set_first_password,
            open_console,
            toast_get,
            toast_open,
            toast_close,
            refresh,
            hide,
            quit,
            install_adb,
            fit,
            get_extra_i18n
        ])
        .setup(|app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let handle = app.handle().clone();
            let (mut cfg, existed) = config::load(&handle);
            let local = local::detect(&cfg.agent_path);
            let found = local.as_ref().map(|l| l.agent_path()).unwrap_or_default();
            let remember = !found.is_empty() && found != cfg.agent_path;
            if remember {
                cfg.agent_path = found;
            }
            if !existed || remember {
                let _ = config::save(&handle, &cfg);
            }
            if let Some((code, strings)) = config::load_i18n_cache(&handle) {
                i18n::set_extra(&code, strings);
            }
            let locale = sys_locale::get_locale().unwrap_or_default();
            let lang = status::resolve_lang(None, &locale);
            let first = Snapshot::blank(status::Level::Unknown, status::Reason::Starting, &lang, false, "");
            app.manage(Shared::new(cfg, first.clone(), local));

            tray::build(&handle, &first)?;

            if let Some(win) = app.get_webview_window("main") {
                let h = handle.clone();
                win.on_window_event(move |event| match event {
                    WindowEvent::Focused(false) => window::auto_hide(&h),
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        window::hide(&h);
                    }
                    _ => {}
                });
            }

            // After an update of Bageo itself: what a put-back set aside goes;
            // `--rollback` puts the previous version back before Bageo starts;
            // while the update's note is there, check it came up as the new
            // version (the setup starts this program with `--after-update`).
            if let Some(dir) = update::program_dir() {
                update::clear_old(&dir);
            }
            if std::env::args().any(|a| a == update::ROLLBACK_ARG) && update::rollback_now(&handle).is_err() {
                tauri::async_runtime::spawn(update::offer_download(handle.clone()));
            }
            poll::spawn(handle.clone());
            tauri::async_runtime::spawn(update::watch(handle.clone()));
            // When Bageo closes itself for its update, this program closes too.
            tauri::async_runtime::spawn(update::close_for_update(handle.clone()));
            // `--set-password`: the installer's last page, while Bageo has no console
            // password yet. The window then asks for it as soon as Bageo is up.
            if !existed || std::env::args().any(|a| a == SET_PASSWORD_ARG) {
                window::show(&handle, None);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to run Bageo Status")
        .run(|app, event| {
            // Whatever ends this program, a Bageo it started must not be left behind.
            if let tauri::RunEvent::Exit = event {
                local::stop(app);
            }
        });
}
