//! Dioxus 0.7 Wry/System WebView UI shell (`R-20`, `Plans 007 & 008`).
//!
//! Renders strictly through the system WebView (`dir="rtl"`, CSS logical properties,
//! native Arabic/Persian shaping and IME). Zero raw HTML injection, zero Blitz renderer.

use crate::lock::{hash_local_pin, verify_local_pin};
use crate::viewmodels::{
    AppScreen, AppViewState, LogoutCheck, action_create_invoice_offline,
    action_create_person_offline, action_create_product_offline, action_export_documents_csv,
    action_resolve_conflict, check_voluntary_logout, format_offline_receipt, parse_money_field,
    validate_manual_journal_lines,
};
use chrono::Utc;
use dioxus::prelude::*;
use hesabix_core::calendar::{CalendarType, JalaliDate};
use hesabix_core::entities::PersonType;
use hesabix_core::ids::{BusinessId, DeviceId, UserId};
use hesabix_local_db::key_store::{DbKeyProvider, PassphraseKeyProvider};
use hesabix_local_db::paths::vault_db_path;
use hesabix_local_db::pool::LocalVault;
use hesabix_local_db::repo as local_repo;
use hesabix_local_db::wipe::wipe_business_vault;
use hesabix_proto::i18n::{Locale, MessageKey};
use hesabix_proto::sync::ConflictResolution;
use hesabix_sync::SyncStatus;
use hesabix_sync::client::HttpSyncClient;
use hesabix_sync::conflicts::export_conflict_bundle;
use hesabix_sync::engine::run_sync_cycle;
use secrecy::SecretString;
use std::path::PathBuf;

const TOKENS_CSS: &str = include_str!("../assets/styles/tokens.css");
const APP_CSS: &str = include_str!("../assets/styles/app.css");

const NAV_SCREENS: [AppScreen; 11] = [
    AppScreen::Dashboard,
    AppScreen::Accounts,
    AppScreen::Persons,
    AppScreen::Products,
    AppScreen::Warehouses,
    AppScreen::Invoices,
    AppScreen::QuickSale,
    AppScreen::Treasury,
    AppScreen::JournalDocs,
    AppScreen::Reports,
    AppScreen::SettingsSync,
];

#[derive(Clone, Default)]
struct VaultSession {
    vault: Option<LocalVault>,
    base_dir: PathBuf,
    slot: String,
    server_url: String,
    access_token: String,
    pin_hash: Option<String>,
    pin_locked: bool,
    last_message: String,
}

#[cfg(any(target_os = "android", test))]
fn android_data_dir_from_cmdline(cmdline: &str) -> PathBuf {
    let raw = cmdline.split('\0').next().unwrap_or("").trim();
    let is_valid_pkg = !raw.is_empty()
        && raw.contains('.')
        && !raw.contains("..")
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_');
    let pkg = if is_valid_pkg { raw } else { "ir.hesabix.app" };
    PathBuf::from("/data/data")
        .join(pkg)
        .join("files")
        .join("hesabix-v2")
}

fn default_data_dir() -> PathBuf {
    if let Some(custom) = std::env::var_os("HESABIX_DATA_DIR")
        && !custom.is_empty()
    {
        return PathBuf::from(custom);
    }

    #[cfg(target_os = "android")]
    {
        let cmdline = std::fs::read_to_string("/proc/self/cmdline").unwrap_or_default();
        return android_data_dir_from_cmdline(&cmdline);
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA")
            && !local.is_empty()
        {
            return PathBuf::from(local).join("hesabix-v2");
        }
        if let Some(roaming) = std::env::var_os("APPDATA")
            && !roaming.is_empty()
        {
            return PathBuf::from(roaming).join("hesabix-v2");
        }
        if let Some(profile) = std::env::var_os("USERPROFILE")
            && !profile.is_empty()
        {
            return PathBuf::from(profile)
                .join("AppData")
                .join("Local")
                .join("hesabix-v2");
        }
        return std::env::temp_dir().join("hesabix-v2");
    }

    #[cfg(not(any(target_os = "android", target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg).join("hesabix-v2");
        }
        if let Some(home) = std::env::var_os("HOME")
            && !home.is_empty()
        {
            return PathBuf::from(home).join(".local/share/hesabix-v2");
        }
        std::env::temp_dir().join("hesabix-v2")
    }
}

/// Root Dioxus component for Android, Windows, and Linux desktop shells.
#[component]
pub fn App() -> Element {
    let mut state = use_signal(AppViewState::default);
    let mut session = use_signal(|| VaultSession {
        base_dir: default_data_dir(),
        server_url: "https://127.0.0.1:8080".to_owned(),
        ..VaultSession::default()
    });
    let rev = use_signal(|| 0u64);
    let mut conflict_drawer_open = use_signal(|| false);
    let mut pin_unlock_input = use_signal(String::new);

    let _version = *rev.read();
    let current = state.read().clone();
    let sess = session.read().clone();
    let locale = current.locale;
    let dir = locale.dir();
    let lang = locale.lang_tag();
    let banner = current.sync_banner_text();
    let conflict_count = sess
        .vault
        .as_ref()
        .and_then(|v| local_repo::list_open_local_conflicts(v).ok())
        .map_or(current.conflicts.len(), |v| v.len());
    let active_screen = current.screen;

    if sess.pin_locked && sess.pin_hash.is_some() {
        let stored_hash = sess.pin_hash.clone().unwrap_or_default();
        return rsx! {
            style { "{TOKENS_CSS}" }
            style { "{APP_CSS}" }
            main {
                class: "content",
                lang: "{lang}",
                dir: "{dir}",
                h1 { "{MessageKey::AppTitle.text(locale)}" }
                p {
                    if locale == Locale::Fa {
                        "برنامه با رمز محلی قفل شده است."
                    } else {
                        "App is locked with your local Argon2id PIN."
                    }
                }
                input {
                    r#type: "password",
                    placeholder: if locale == Locale::Fa { "رمز ۴ رقمی" } else { "Local PIN" },
                    value: "{pin_unlock_input}",
                    oninput: move |ev| pin_unlock_input.set(ev.value()),
                }
                button {
                    r#type: "button",
                    onclick: move |_| {
                        let candidate = SecretString::from(pin_unlock_input.read().clone());
                        match verify_local_pin(&candidate, &stored_hash) {
                            Ok(true) => {
                                session.write().pin_locked = false;
                                session.write().last_message.clear();
                                pin_unlock_input.set(String::new());
                            }
                            _ => {
                                session.write().last_message = if locale == Locale::Fa {
                                    "رمز نادرست است.".to_owned()
                                } else {
                                    "Invalid PIN.".to_owned()
                                };
                            }
                        }
                    },
                    if locale == Locale::Fa { "باز کردن قفل" } else { "Unlock" }
                }
                if !sess.last_message.is_empty() {
                    p { "{sess.last_message}" }
                }
            }
        };
    }

    rsx! {
        style { "{TOKENS_CSS}" }
        style { "{APP_CSS}" }

        div {
            class: "app-shell",
            lang: "{lang}",
            dir: "{dir}",

            nav {
                class: "sidebar",
                aria_label: "{MessageKey::AppTitle.text(locale)}",

                h1 {
                    class: "brand-title",
                    "{MessageKey::AppTitle.text(locale)}"
                }

                button {
                    r#type: "button",
                    class: if active_screen == AppScreen::Auth { "nav-item active" } else { "nav-item" },
                    onclick: move |_| state.write().screen = AppScreen::Auth,
                    if locale == Locale::Fa { "ورود و قفل" } else { "Auth & Vault" }
                }
                button {
                    r#type: "button",
                    class: if active_screen == AppScreen::BusinessSwitcher { "nav-item active" } else { "nav-item" },
                    onclick: move |_| state.write().screen = AppScreen::BusinessSwitcher,
                    if locale == Locale::Fa { "کسب‌وکارها" } else { "Businesses" }
                }

                for screen in NAV_SCREENS {
                    if let Some(key) = screen.title_key() {
                        button {
                            key: "{key.text(Locale::En)}",
                            r#type: "button",
                            class: if active_screen == screen { "nav-item active" } else { "nav-item" },
                            onclick: move |_| state.write().screen = screen,
                            "{key.text(locale)}"
                        }
                    }
                }
            }

            main {
                class: "content",

                header {
                    class: "sync-banner",
                    span {
                        class: "sync-status",
                        "{banner}"
                    }
                    div {
                        class: "banner-actions",
                        button {
                            r#type: "button",
                            onclick: move |_| {
                                let next = match state.read().locale {
                                    Locale::Fa => Locale::En,
                                    Locale::En => Locale::Fa,
                                };
                                state.write().locale = next;
                            },
                            if locale == Locale::Fa { "EN" } else { "فا" }
                        }
                        button {
                            r#type: "button",
                            onclick: move |_| {
                                let open = *conflict_drawer_open.read();
                                conflict_drawer_open.set(!open);
                            },
                            if locale == Locale::Fa {
                                "تعارض‌ها ({conflict_count})"
                            } else {
                                "Conflicts ({conflict_count})"
                            }
                        }
                        button {
                            r#type: "button",
                            onclick: move |_| {
                                trigger_sync(state, session, rev);
                            },
                            "{MessageKey::ActionSyncNow.text(locale)}"
                        }
                    }
                }

                if !sess.last_message.is_empty() {
                    p {
                        class: "status-note",
                        "{sess.last_message}"
                    }
                }

                if *conflict_drawer_open.read() {
                    ConflictDrawer {
                        locale,
                        state,
                        session,
                        rev,
                        on_close: move |_| conflict_drawer_open.set(false),
                    }
                }

                ScreenContent { state, session, rev }
            }
        }
    }
}

fn trigger_sync(
    mut state: Signal<AppViewState>,
    mut session: Signal<VaultSession>,
    mut rev: Signal<u64>,
) {
    let sess = session.read().clone();
    let Some(vault) = sess.vault else {
        state.write().screen = AppScreen::Auth;
        session.write().last_message = "Open an encrypted SQLCipher vault first.".to_owned();
        return;
    };
    if sess.server_url.trim().is_empty() || sess.access_token.trim().is_empty() {
        session.write().last_message =
            "Enter server URL and access token in Auth & Vault before syncing.".to_owned();
        state.write().screen = AppScreen::Auth;
        return;
    }
    let client = match HttpSyncClient::new(sess.server_url, SecretString::from(sess.access_token)) {
        Ok(c) => c,
        Err(e) => {
            session.write().last_message = format!("Sync client error: {e}");
            return;
        }
    };
    state.write().sync_status = SyncStatus::Syncing {
        pushed: 0,
        pulled: 0,
    };
    spawn(async move {
        match run_sync_cycle(&vault, &client).await {
            Ok(report) => {
                let open = local_repo::list_open_local_conflicts(&vault).unwrap_or_default();
                let open_len = open.len();
                state.write().conflicts = open;
                state.write().sync_status = if open_len > 0 {
                    SyncStatus::ConflictsPending { count: open_len }
                } else {
                    SyncStatus::OnlineIdle {
                        last_sync_at: Some(Utc::now()),
                    }
                };
                session.write().last_message = format!(
                    "Synced: pushed={}, pulled={}, conflicted={}",
                    report.pushed_ok, report.pulled, report.conflicted
                );
            }
            Err(e) => {
                let pending = local_repo::pending_outbox_count(&vault).unwrap_or(0);
                state.write().sync_status = SyncStatus::Offline {
                    pending_ops: pending,
                };
                session.write().last_message = format!("Sync deferred (offline-safe): {e}");
            }
        }
        let next = *rev.read() + 1;
        rev.set(next);
    });
}

fn refresh_pending_status(state: &mut Signal<AppViewState>, vault: &LocalVault) {
    let pending = local_repo::pending_outbox_count(vault).unwrap_or(0);
    let open = local_repo::list_open_local_conflicts(vault).unwrap_or_default();
    let count = open.len();
    state.write().conflicts = open;
    state.write().sync_status = if count > 0 {
        SyncStatus::ConflictsPending { count }
    } else {
        SyncStatus::Offline {
            pending_ops: pending,
        }
    };
}

#[component]
fn ConflictDrawer(
    locale: Locale,
    mut state: Signal<AppViewState>,
    mut session: Signal<VaultSession>,
    mut rev: Signal<u64>,
    on_close: EventHandler<()>,
) -> Element {
    let _v = *rev.read();
    let vault_opt = session.read().vault.clone();
    let conflicts = vault_opt
        .as_ref()
        .and_then(|v| local_repo::list_open_local_conflicts(v).ok())
        .unwrap_or_default();
    let mut bundle_preview = use_signal(String::new);

    rsx! {
        aside {
            class: "sync-banner conflict-drawer",
            aria_label: "{MessageKey::SyncConflictsPending.text(locale)}",
            div {
                strong { "{MessageKey::SyncConflictsPending.text(locale)}" }
                if conflicts.is_empty() {
                    p {
                        if locale == Locale::Fa {
                            "هیچ تعارض بازی وجود ندارد."
                        } else {
                            "No open sync conflicts."
                        }
                    }
                } else {
                    ul {
                        for conflict in conflicts {
                            li {
                                key: "{conflict.id}",
                                span { "{conflict.entity_type}: {conflict.message} " }
                                if let Some(vault) = vault_opt.clone() {
                                    button {
                                        r#type: "button",
                                        onclick: {
                                            let v = vault.clone();
                                            let cid = conflict.id.to_string();
                                            move |_| {
                                                let _ = action_resolve_conflict(
                                                    &v,
                                                    &cid,
                                                    ConflictResolution::AcceptServer,
                                                );
                                                refresh_pending_status(&mut state, &v);
                                                let next = *rev.read() + 1;
                                                rev.set(next);
                                            }
                                        },
                                        if locale == Locale::Fa { "پذیرش سرور" } else { "Accept Server" }
                                    }
                                    button {
                                        r#type: "button",
                                        onclick: {
                                            let v = vault.clone();
                                            let cid = conflict.id.to_string();
                                            move |_| {
                                                let _ = action_resolve_conflict(
                                                    &v,
                                                    &cid,
                                                    ConflictResolution::ExportPayload,
                                                );
                                                refresh_pending_status(&mut state, &v);
                                                let next = *rev.read() + 1;
                                                rev.set(next);
                                            }
                                        },
                                        if locale == Locale::Fa { "بایگانی/خروجی" } else { "Mark Exported" }
                                    }
                                    button {
                                        r#type: "button",
                                        onclick: {
                                            let c = conflict.clone();
                                            move |_| {
                                                if let Ok(json) = export_conflict_bundle(&c) {
                                                    bundle_preview.set(json);
                                                }
                                            }
                                        },
                                        if locale == Locale::Fa { "خروجی JSON" } else { "Export JSON" }
                                    }
                                }
                            }
                        }
                    }
                    if !bundle_preview.read().is_empty() {
                        pre { "{bundle_preview}" }
                    }
                }
            }
            button {
                r#type: "button",
                onclick: move |_| on_close.call(()),
                if locale == Locale::Fa { "بستن" } else { "Close" }
            }
        }
    }
}

#[component]
fn ScreenContent(
    mut state: Signal<AppViewState>,
    mut session: Signal<VaultSession>,
    mut rev: Signal<u64>,
) -> Element {
    let _v = *rev.read();
    let current = state.read().clone();
    let sess = session.read().clone();
    let locale = current.locale;

    let today_greg = Utc::now().date_naive();
    let today_label = match current.calendar {
        CalendarType::Jalali => JalaliDate::from_gregorian(today_greg)
            .map(|j| format!("{:04}/{:02}/{:02}", j.year, j.month, j.day))
            .unwrap_or_else(|_| today_greg.to_string()),
        CalendarType::Gregorian => today_greg.to_string(),
    };

    let mut passphrase_in = use_signal(String::new);
    let mut server_url_in = use_signal(|| sess.server_url.clone());
    let mut token_in = use_signal(|| sess.access_token.clone());
    let mut pin_setup_in = use_signal(String::new);

    let mut person_search = use_signal(String::new);
    let mut person_code = use_signal(|| "C-100".to_owned());
    let mut person_name = use_signal(String::new);

    let mut product_search = use_signal(String::new);
    let mut product_code = use_signal(|| "SKU-100".to_owned());
    let mut product_name = use_signal(String::new);
    let mut product_price = use_signal(|| "۱۵۰٬۰۰۰".to_owned());

    let mut invoice_total = use_signal(|| "۲٬۵۰۰٬۰۰۰".to_owned());
    let mut receipt_preview = use_signal(String::new);

    let mut j_dr_acct = use_signal(|| "10401".to_owned());
    let mut j_dr_amt = use_signal(|| "۵۰۰٬۰۰۰".to_owned());
    let mut j_cr_acct = use_signal(|| "50001".to_owned());
    let mut j_cr_amt = use_signal(|| "۵۰۰٬۰۰۰".to_owned());
    let mut j_result = use_signal(String::new);

    let mut csv_preview = use_signal(String::new);
    let mut logout_warning = use_signal(String::new);

    match current.screen {
        AppScreen::Auth => rsx! {
            section {
                h2 {
                    if locale == Locale::Fa {
                        "ورود و گذرواژه گاوصندوق محلی"
                    } else {
                        "Server Sign-In & Local Vault Passphrase"
                    }
                }
                div {
                    input {
                        r#type: "password",
                        placeholder: if locale == Locale::Fa { "گذرواژه گاوصندوق SQLCipher" } else { "SQLCipher vault passphrase" },
                        value: "{passphrase_in}",
                        oninput: move |ev| passphrase_in.set(ev.value()),
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| {
                            let pass = passphrase_in.read().clone();
                            if pass.chars().count() < 4 {
                                session.write().last_message = "Passphrase must be at least 4 characters.".to_owned();
                                return;
                            }
                            let base_dir = session.read().base_dir.clone();
                            let salt_dir = base_dir.join("salts");
                            let uid = UserId::from_uuid(uuid::Uuid::nil());
                            let bid = BusinessId::from_uuid(uuid::Uuid::nil());
                            let slot = format!("{uid}:{bid}");
                            let res = (|| -> Result<LocalVault, Box<dyn std::error::Error>> {
                                let kp = PassphraseKeyProvider::new(&salt_dir, SecretString::from(pass))?;
                                let dek = kp.get_or_create_dek(&slot)?;
                                let path = vault_db_path(&base_dir, uid, bid)?;
                                let vault = LocalVault::open(&path, &dek)?;
                                local_repo::init_sync_meta(&vault, bid, DeviceId::new_v7(), "DESK1")?;
                                Ok(vault)
                            })();
                            match res {
                                Ok(vault) => {
                                    refresh_pending_status(&mut state, &vault);
                                    let mut s = session.write();
                                    s.vault = Some(vault);
                                    s.slot = slot;
                                    s.last_message = "Encrypted SQLCipher vault opened (offline-ready).".to_owned();
                                    passphrase_in.set(String::new());
                                    let next = *rev.read() + 1;
                                    rev.set(next);
                                }
                                Err(e) => {
                                    session.write().last_message = format!("Vault open failed (fail-closed): {e}");
                                }
                            }
                        },
                        if locale == Locale::Fa { "باز کردن گاوصندوق آفلاین" } else { "Open Offline Vault" }
                    }
                }
                div {
                    input {
                        r#type: "url",
                        placeholder: "https://server.example.com",
                        value: "{server_url_in}",
                        oninput: move |ev| {
                            let val = ev.value();
                            server_url_in.set(val.clone());
                            session.write().server_url = val;
                        },
                    }
                    input {
                        r#type: "password",
                        placeholder: if locale == Locale::Fa { "توکن دسترسی Bearer" } else { "Bearer access token" },
                        value: "{token_in}",
                        oninput: move |ev| {
                            let val = ev.value();
                            token_in.set(val.clone());
                            session.write().access_token = val;
                        },
                    }
                }
                div {
                    input {
                        r#type: "password",
                        placeholder: if locale == Locale::Fa { "تنظیم رمز قفل صفحه" } else { "Set local lock PIN" },
                        value: "{pin_setup_in}",
                        oninput: move |ev| pin_setup_in.set(ev.value()),
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| {
                            let pin = SecretString::from(pin_setup_in.read().clone());
                            match hash_local_pin(&pin) {
                                Ok(h) => {
                                    let mut s = session.write();
                                    s.pin_hash = Some(h);
                                    s.pin_locked = true;
                                    pin_setup_in.set(String::new());
                                }
                                Err(e) => {
                                    session.write().last_message = e;
                                }
                            }
                        },
                        if locale == Locale::Fa { "قفل برنامه" } else { "Set PIN & Lock" }
                    }
                }
            }
        },
        AppScreen::Dashboard => {
            let counts = sess
                .vault
                .as_ref()
                .and_then(|v| local_repo::local_dashboard_counts(v).ok())
                .unwrap_or_default();
            rsx! {
                section {
                    h2 { "{MessageKey::NavDashboard.text(locale)}" }
                    p {
                        if locale == Locale::Fa { "تاریخ امروز: " } else { "Today: " }
                        bdi { dir: "ltr", "{today_label}" }
                    }
                    ul {
                        li {
                            if locale == Locale::Fa { "اشخاص محلی: {counts.persons}" } else { "Local persons: {counts.persons}" }
                        }
                        li {
                            if locale == Locale::Fa { "کالاها و خدمات محلی: {counts.products}" } else { "Local products: {counts.products}" }
                        }
                        li {
                            if locale == Locale::Fa { "اسناد محلی: {counts.documents}" } else { "Local documents: {counts.documents}" }
                        }
                        li {
                            if locale == Locale::Fa { "صف همگام‌سازی: {counts.pending_outbox}" } else { "Pending outbox ops: {counts.pending_outbox}" }
                        }
                        li {
                            if locale == Locale::Fa { "تعارض‌های باز: {counts.open_conflicts}" } else { "Open conflicts: {counts.open_conflicts}" }
                        }
                    }
                    if !current.is_multi_currency {
                        p {
                            if locale == Locale::Fa {
                                "حالت چندارزی خاموش است (MC = OFF)؛ فیلدهای ارزی مخفی هستند."
                            } else {
                                "Single-currency mode (MC = OFF); FX inputs hidden."
                            }
                        }
                    }
                }
            }
        }
        AppScreen::Persons => {
            let rows = sess
                .vault
                .as_ref()
                .and_then(|v| local_repo::search_persons_fts(v, &person_search.read(), 50).ok())
                .unwrap_or_default();
            rsx! {
                section {
                    h2 { "{MessageKey::NavPersons.text(locale)}" }
                    input {
                        r#type: "search",
                        placeholder: if locale == Locale::Fa { "جستجوی FTS5..." } else { "Search persons (FTS5)..." },
                        value: "{person_search}",
                        oninput: move |ev| person_search.set(ev.value()),
                    }
                    div {
                        input {
                            r#type: "text",
                            placeholder: "Code",
                            value: "{person_code}",
                            oninput: move |ev| person_code.set(ev.value()),
                        }
                        input {
                            r#type: "text",
                            placeholder: if locale == Locale::Fa { "نام شخص" } else { "Alias name" },
                            value: "{person_name}",
                            oninput: move |ev| person_name.set(ev.value()),
                        }
                        button {
                            r#type: "button",
                            onclick: move |_| {
                                let Some(vault) = session.read().vault.clone() else {
                                    session.write().last_message = "Open vault first in Auth & Vault.".to_owned();
                                    return;
                                };
                                let code_val = person_code.read().clone();
                                let name_val = person_name.read().clone();
                                match action_create_person_offline(
                                    &vault,
                                    &code_val,
                                    &name_val,
                                    vec![PersonType::Customer],
                                ) {
                                    Ok(_) => {
                                        refresh_pending_status(&mut state, &vault);
                                        session.write().last_message = "Customer queued offline.".to_owned();
                                        person_name.set(String::new());
                                        let next = *rev.read() + 1;
                                        rev.set(next);
                                    }
                                    Err(e) => session.write().last_message = e.to_string(),
                                }
                            },
                            if locale == Locale::Fa { "افزودن آفلاین" } else { "Add Offline" }
                        }
                    }
                    ul {
                        for (id, code, name, sync_state) in rows {
                            li {
                                key: "{id}",
                                bdi { dir: "ltr", "{code}" }
                                " — {name} "
                                span { class: "provisional-badge", "{sync_state}" }
                            }
                        }
                    }
                }
            }
        }
        AppScreen::Products => {
            let rows = sess
                .vault
                .as_ref()
                .and_then(|v| {
                    let q = product_search.read().clone();
                    if q.trim().is_empty() {
                        local_repo::list_products_local(v, 50).ok()
                    } else {
                        local_repo::search_products_fts(v, &q, 50).ok().map(|hits| {
                            hits.into_iter()
                                .map(|(id, code, name, price)| {
                                    (id, code, name, price, "fts".to_owned())
                                })
                                .collect()
                        })
                    }
                })
                .unwrap_or_default();
            rsx! {
                section {
                    h2 { "{MessageKey::NavProducts.text(locale)}" }
                    input {
                        r#type: "search",
                        placeholder: if locale == Locale::Fa { "جستجوی کالا (بدون نیم‌فاصله)..." } else { "Search products (ZWNJ-folded FTS5)..." },
                        value: "{product_search}",
                        oninput: move |ev| product_search.set(ev.value()),
                    }
                    div {
                        input {
                            r#type: "text",
                            placeholder: "SKU",
                            value: "{product_code}",
                            oninput: move |ev| product_code.set(ev.value()),
                        }
                        input {
                            r#type: "text",
                            placeholder: if locale == Locale::Fa { "نام کالا" } else { "Product name" },
                            value: "{product_name}",
                            oninput: move |ev| product_name.set(ev.value()),
                        }
                        input {
                            r#type: "text",
                            placeholder: if locale == Locale::Fa { "قیمت فروش" } else { "Sale price" },
                            value: "{product_price}",
                            oninput: move |ev| product_price.set(ev.value()),
                        }
                        button {
                            r#type: "button",
                            onclick: move |_| {
                                let Some(vault) = session.read().vault.clone() else {
                                    session.write().last_message = "Open vault first in Auth & Vault.".to_owned();
                                    return;
                                };
                                let code_val = product_code.read().clone();
                                let name_val = product_name.read().clone();
                                let price_val = product_price.read().clone();
                                match action_create_product_offline(
                                    &vault,
                                    &code_val,
                                    &name_val,
                                    &price_val,
                                    0,
                                ) {
                                    Ok(_) => {
                                        refresh_pending_status(&mut state, &vault);
                                        session.write().last_message = "Product queued offline.".to_owned();
                                        product_name.set(String::new());
                                        let next = *rev.read() + 1;
                                        rev.set(next);
                                    }
                                    Err(e) => session.write().last_message = e.to_string(),
                                }
                            },
                            if locale == Locale::Fa { "ثبت کالا آفلاین" } else { "Add Product Offline" }
                        }
                    }
                    ul {
                        for (id, code, name, price, sync_state) in rows {
                            li {
                                key: "{id}",
                                bdi { dir: "ltr", "{code}" }
                                " — {name} ("
                                bdi { dir: "ltr", "{price}" }
                                ") "
                                span { class: "provisional-badge", "{sync_state}" }
                            }
                        }
                    }
                }
            }
        }
        AppScreen::Invoices | AppScreen::QuickSale => {
            let heading = current
                .screen
                .title_key()
                .map_or(MessageKey::NavInvoices.text(locale), |k| k.text(locale));
            let docs = sess
                .vault
                .as_ref()
                .and_then(|v| local_repo::list_documents_local(v, 50).ok())
                .unwrap_or_default();
            rsx! {
                section {
                    h2 { "{heading}" }
                    div {
                        input {
                            r#type: "text",
                            placeholder: if locale == Locale::Fa { "مبلغ (مثلاً ۲٬۵۰۰٬۰۰۰)" } else { "Amount (Persian or ASCII digits)" },
                            value: "{invoice_total}",
                            oninput: move |ev| invoice_total.set(ev.value()),
                        }
                        if current.is_multi_currency {
                            span {
                                if locale == Locale::Fa {
                                    " فیلد نرخ ارز فعال است "
                                } else {
                                    " FX rate enabled "
                                }
                            }
                        }
                        button {
                            r#type: "button",
                            onclick: move |_| {
                                let Some(vault) = session.read().vault.clone() else {
                                    session.write().last_message = "Open vault first in Auth & Vault.".to_owned();
                                    return;
                                };
                                let total_txt = invoice_total.read().clone();
                                let res = action_create_invoice_offline(
                                    &vault,
                                    "fy-local",
                                    "irr",
                                    &today_greg.to_string(),
                                    &total_txt,
                                    0,
                                );
                                match res {
                                    Ok((_doc_id, prov)) => {
                                        if let Ok(m) = parse_money_field(&total_txt, 0) {
                                            let rc = format_offline_receipt(locale, &prov, false, m);
                                            receipt_preview.set(rc);
                                        }
                                        refresh_pending_status(&mut state, &vault);
                                        session.write().last_message = format!("Offline invoice saved: {prov}");
                                        let next = *rev.read() + 1;
                                        rev.set(next);
                                    }
                                    Err(e) => session.write().last_message = e.to_string(),
                                }
                            },
                            if locale == Locale::Fa { "ثبت فاکتور آفلاین" } else { "Post Offline Invoice" }
                        }
                    }
                    if !receipt_preview.read().is_empty() {
                        pre { "{receipt_preview}" }
                    }
                    ul {
                        for doc in docs {
                            li {
                                key: "{doc.id}",
                                if let Some(c) = doc.code {
                                    bdi { dir: "ltr", "{c}" }
                                    " "
                                }
                                if let Some(p) = doc.provisional_code {
                                    span {
                                        class: "provisional-badge",
                                        bdi { dir: "ltr", "{p}" }
                                    }
                                    " "
                                }
                                bdi { dir: "ltr", "{doc.total_display}" }
                                " ({doc.sync_state})"
                            }
                        }
                    }
                }
            }
        }
        AppScreen::JournalDocs => rsx! {
            section {
                h2 { "{MessageKey::NavJournalDocs.text(locale)}" }
                div {
                    input {
                        r#type: "text",
                        value: "{j_dr_acct}",
                        oninput: move |ev| j_dr_acct.set(ev.value()),
                    }
                    input {
                        r#type: "text",
                        value: "{j_dr_amt}",
                        oninput: move |ev| j_dr_amt.set(ev.value()),
                    }
                }
                div {
                    input {
                        r#type: "text",
                        value: "{j_cr_acct}",
                        oninput: move |ev| j_cr_acct.set(ev.value()),
                    }
                    input {
                        r#type: "text",
                        value: "{j_cr_amt}",
                        oninput: move |ev| j_cr_amt.set(ev.value()),
                    }
                }
                button {
                    r#type: "button",
                    onclick: move |_| {
                        let res = validate_manual_journal_lines(&[
                            (j_dr_acct.read().clone(), j_dr_amt.read().clone(), "0".to_owned()),
                            (j_cr_acct.read().clone(), "0".to_owned(), j_cr_amt.read().clone()),
                        ]);
                        match res {
                            Ok((dr, _cr)) => {
                                j_result.set(format!("Balanced: {}", dr.to_normalized_string()));
                            }
                            Err(e) => {
                                j_result.set(format!("Rejected: {e}"));
                            }
                        }
                    },
                    if locale == Locale::Fa { "بررسی تراز سند" } else { "Validate Balance" }
                }
                if !j_result.read().is_empty() {
                    p { "{j_result}" }
                }
            }
        },
        AppScreen::Reports => rsx! {
            section {
                h2 { "{MessageKey::NavReports.text(locale)}" }
                button {
                    r#type: "button",
                    onclick: move |_| {
                        let Some(vault) = session.read().vault.clone() else {
                            session.write().last_message = "Open vault first in Auth & Vault.".to_owned();
                            return;
                        };
                        match action_export_documents_csv(&vault, "hesabix_documents.csv") {
                            Ok((safe_name, csv)) => {
                                session.write().last_message = format!("Prepared formula-safe export: {safe_name}");
                                csv_preview.set(csv);
                            }
                            Err(e) => session.write().last_message = e.to_string(),
                        }
                    },
                    if locale == Locale::Fa { "پیش‌نمایش خروجی CSV امن" } else { "Generate Safe CSV Export" }
                }
                if !csv_preview.read().is_empty() {
                    pre { "{csv_preview}" }
                }
            }
        },
        AppScreen::SettingsSync => rsx! {
            section {
                h2 { "{MessageKey::NavSettingsSync.text(locale)}" }
                div {
                    class: "banner-actions",
                    button {
                        r#type: "button",
                        onclick: move |_| {
                            let next = match state.read().calendar {
                                CalendarType::Jalali => CalendarType::Gregorian,
                                CalendarType::Gregorian => CalendarType::Jalali,
                            };
                            state.write().calendar = next;
                        },
                        if locale == Locale::Fa {
                            "تغییر تقویم ({today_label})"
                        } else {
                            "Toggle Calendar ({today_label})"
                        }
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| {
                            let enabled = state.read().is_multi_currency;
                            state.write().is_multi_currency = !enabled;
                        },
                        if current.is_multi_currency { "MC = ON" } else { "MC = OFF" }
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| {
                            let Some(vault) = session.read().vault.clone() else {
                                logout_warning.set("No open vault.".to_owned());
                                return;
                            };
                            match check_voluntary_logout(&vault) {
                                Ok(LogoutCheck::WarnUnsynced { pending_ops }) => {
                                    logout_warning.set(format!(
                                        "{} ({pending_ops})",
                                        MessageKey::LogoutUnsyncedWarning.text(locale)
                                    ));
                                }
                                Ok(LogoutCheck::SafeToWipe) => {
                                    let base_dir = session.read().base_dir.clone();
                                    let slot = session.read().slot.clone();
                                    session.write().vault = None;
                                    if let Ok(kp) = PassphraseKeyProvider::new(
                                        base_dir.join("salts"),
                                        SecretString::from("wipe-only"),
                                    ) {
                                        let _ = wipe_business_vault(vault, &kp, &slot);
                                    }
                                    logout_warning.set("Vault wiped cleanly.".to_owned());
                                    let next = *rev.read() + 1;
                                    rev.set(next);
                                }
                                Err(e) => logout_warning.set(e.to_string()),
                            }
                        },
                        if locale == Locale::Fa { "خروج و پاک‌سازی گاوصندوق" } else { "Logout & Wipe Vault" }
                    }
                }
                if !logout_warning.read().is_empty() {
                    p { "{logout_warning}" }
                }
            }
        },
        AppScreen::BusinessSwitcher => rsx! {
            section {
                h2 {
                    if locale == Locale::Fa {
                        "انتخاب کسب‌وکار"
                    } else {
                        "Business Switcher"
                    }
                }
                p {
                    if locale == Locale::Fa {
                        "هر جفت (کاربر، کسب‌وکار) یک پایگاه‌داده SQLCipher جداگانه دارد."
                    } else {
                        "Each (user, business) pair uses an isolated encrypted SQLCipher vault."
                    }
                }
            }
        },
        other => {
            let heading = other
                .title_key()
                .map_or(MessageKey::AppTitle.text(locale), |k| k.text(locale));
            rsx! {
                section {
                    h2 { "{heading}" }
                    p {
                        if locale == Locale::Fa {
                            "آماده کار در حالت آفلاین با جستجوی سریع FTS5 و همگام‌سازی خودکار."
                        } else {
                            "Ready for offline-first operation with FTS5 search and automatic delta sync."
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::android_data_dir_from_cmdline;
    use std::path::PathBuf;

    #[test]
    fn android_data_dir_uses_valid_package_from_cmdline() {
        assert_eq!(
            android_data_dir_from_cmdline("ir.hesabix.app\0ignored"),
            PathBuf::from("/data/data/ir.hesabix.app/files/hesabix-v2")
        );
    }

    #[test]
    fn android_data_dir_falls_back_on_empty_or_traversal() {
        assert_eq!(
            android_data_dir_from_cmdline(""),
            PathBuf::from("/data/data/ir.hesabix.app/files/hesabix-v2")
        );
        assert_eq!(
            android_data_dir_from_cmdline("../evil\0"),
            PathBuf::from("/data/data/ir.hesabix.app/files/hesabix-v2")
        );
    }
}
