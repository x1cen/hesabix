//! Native 120 FPS GPU-accelerated GPUI 0.3 (`gpui-kit 1.0`) desktop UI shell
//! for Linux (Wayland/X11) and Windows (Direct3D 11 / DirectWrite).
//!
//! Zero WebView overhead, native RTL/LTR layout mirroring, exact `Decimal` math,
//! and isolated AES-256 SQLCipher offline vaults with automatic sync reconciliation.

use crate::lock::{hash_local_pin, verify_local_pin};
use crate::security::is_allowed_external_url;
use crate::viewmodels::{
    AppScreen, AppViewState, LogoutCheck, action_create_invoice_offline,
    action_create_person_offline, action_create_product_offline, action_export_documents_csv,
    action_resolve_conflict, check_voluntary_logout, format_offline_receipt, parse_money_field,
    validate_manual_journal_lines,
};
use chrono::Utc;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Theme};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, TaskExt as _, TitlebarOptions, Window, WindowBounds, WindowOptions,
    div, px, rgb, size,
};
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
use std::borrow::Cow;
use std::path::PathBuf;

const APP_FONT_FAMILY: &str = "Gheychi Fa";
const APP_FONT_FAMILY_SEMIBOLD: &str = "Gheychi Fa SemiBold";
const FONT_GHEYCHI_FA_REGULAR: &[u8] = include_bytes!("../assets/fonts/GheychiFa-Regular.ttf");
const FONT_GHEYCHI_FA_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/GheychiFa-SemiBold.ttf");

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

fn default_data_dir() -> PathBuf {
    if let Some(custom) = std::env::var_os("HESABIX_DATA_DIR")
        && !custom.is_empty()
    {
        return PathBuf::from(custom);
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

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME")
            && !home.is_empty()
        {
            return PathBuf::from(home).join("Library/Application Support/ir.hesabix.app");
        }
        return std::env::temp_dir().join("hesabix-v2");
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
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

fn jalali_today_str() -> String {
    JalaliDate::from_gregorian(Utc::now().date_naive())
        .map(|j| format!("{:04}/{:02}/{:02}", j.year, j.month, j.day))
        .unwrap_or_default()
}

/// Launches the native GPUI 0.3 desktop window for Linux and Windows.
pub fn run_desktop_app() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            if let Err(err) = cx.text_system().add_fonts(vec![
                Cow::Borrowed(FONT_GHEYCHI_FA_REGULAR),
                Cow::Borrowed(FONT_GHEYCHI_FA_SEMIBOLD),
            ]) {
                tracing::warn!(error = %err, "failed to register bundled GheychiFa fonts");
            }
            Theme::global_mut(cx).font_family = SharedString::from(APP_FONT_FAMILY);
            let bounds = Bounds::centered(None, size(px(1240.0), px(820.0)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    app_id: Some("hesabix".to_owned()),
                    titlebar: Some(TitlebarOptions {
                        title: Some(SharedString::from("Hesabix — حسابیکس")),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| HesabixDesktopApp::new(window, cx)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

struct VaultSession {
    vault: Option<LocalVault>,
    base_dir: PathBuf,
    slot: String,
    pin_hash: Option<String>,
    pin_locked: bool,
    status_message: String,
    last_receipt: String,
    last_csv: String,
    journal_status: String,
    pending_wipe_confirm: bool,
}

impl Default for VaultSession {
    fn default() -> Self {
        Self {
            vault: None,
            base_dir: default_data_dir(),
            slot: "default-business".to_owned(),
            pin_hash: None,
            pin_locked: false,
            status_message: String::new(),
            last_receipt: String::new(),
            last_csv: String::new(),
            journal_status: String::new(),
            pending_wipe_confirm: false,
        }
    }
}

struct HesabixDesktopApp {
    state: AppViewState,
    session: VaultSession,
    conflict_drawer_open: bool,
    sync_in_flight: bool,

    // GPUI input entities
    passphrase_input: Entity<InputState>,
    slot_input: Entity<InputState>,
    server_url_input: Entity<InputState>,
    token_input: Entity<InputState>,
    pin_setup_input: Entity<InputState>,
    pin_unlock_input: Entity<InputState>,
    person_code_input: Entity<InputState>,
    person_name_input: Entity<InputState>,
    person_search_input: Entity<InputState>,
    product_code_input: Entity<InputState>,
    product_name_input: Entity<InputState>,
    product_price_input: Entity<InputState>,
    product_search_input: Entity<InputState>,
    invoice_amount_input: Entity<InputState>,
    journal_debit_input: Entity<InputState>,
    journal_credit_input: Entity<InputState>,
}

impl HesabixDesktopApp {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let make_input =
            |placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
                cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
            };

        Self {
            state: AppViewState::default(),
            session: VaultSession::default(),
            conflict_drawer_open: false,
            sync_in_flight: false,
            passphrase_input: make_input("Vault passphrase (min 6 chars)", window, cx),
            slot_input: make_input("Business slot (default-business)", window, cx),
            server_url_input: make_input("https://sync.example.com", window, cx),
            token_input: make_input("Bearer access token", window, cx),
            pin_setup_input: make_input("Set 4+ char Argon2id PIN", window, cx),
            pin_unlock_input: make_input("Enter PIN to unlock", window, cx),
            person_code_input: make_input("Code (e.g. C-101)", window, cx),
            person_name_input: make_input("Name / Company", window, cx),
            person_search_input: make_input("FTS5 search persons...", window, cx),
            product_code_input: make_input("SKU (e.g. P-201)", window, cx),
            product_name_input: make_input("Product / service name", window, cx),
            product_price_input: make_input("Price (Persian/ASCII digits)", window, cx),
            product_search_input: make_input("FTS5 search products...", window, cx),
            invoice_amount_input: make_input("Total amount (e.g. ۱۲۵۰۰۰)", window, cx),
            journal_debit_input: make_input("Debit total", window, cx),
            journal_credit_input: make_input("Credit total", window, cx),
        }
    }

    fn text(&self, fa: &'static str, en: &'static str) -> &'static str {
        if self.state.locale == Locale::Fa {
            fa
        } else {
            en
        }
    }

    fn open_vault(&mut self, cx: &mut Context<Self>) {
        let pass = self.passphrase_input.read(cx).value().to_string();
        if pass.chars().count() < 6 {
            self.session.status_message = self
                .text(
                    "رمز خزانه باید حداقل ۶ کاراکتر باشد.",
                    "Vault passphrase must be at least 6 characters.",
                )
                .to_owned();
            cx.notify();
            return;
        }
        let raw_slot = self.slot_input.read(cx).value().to_string();
        let slot = if raw_slot.trim().is_empty() {
            "default-business".to_owned()
        } else {
            raw_slot.trim().to_owned()
        };

        let salt_dir = self.session.base_dir.join("salts");
        let provider = match PassphraseKeyProvider::new(&salt_dir, SecretString::from(pass)) {
            Ok(p) => p,
            Err(e) => {
                self.session.status_message = format!("Key provider error: {e}");
                cx.notify();
                return;
            }
        };
        let dek = match provider.get_or_create_dek(&slot) {
            Ok(k) => k,
            Err(e) => {
                self.session.status_message = format!("DEK derivation failed: {e}");
                cx.notify();
                return;
            }
        };
        let user_id = UserId::from_uuid(uuid::Uuid::nil());
        let business_id = BusinessId::from_uuid(uuid::Uuid::nil());
        let db_path = match vault_db_path(&self.session.base_dir, user_id, business_id) {
            Ok(p) => p,
            Err(e) => {
                self.session.status_message = format!("Vault path error: {e}");
                cx.notify();
                return;
            }
        };
        match LocalVault::open(&db_path, &dek) {
            Ok(vault) => {
                if local_repo::get_sync_meta(&vault).is_err() {
                    let _ = local_repo::init_sync_meta(
                        &vault,
                        business_id,
                        DeviceId::new_v7(),
                        "GPUI1",
                    );
                }
                let pending = local_repo::pending_outbox_count(&vault).unwrap_or(0);
                self.state.sync_status = SyncStatus::Offline {
                    pending_ops: pending.max(0),
                };
                self.state.conflicts =
                    local_repo::list_open_local_conflicts(&vault).unwrap_or_default();
                self.session.vault = Some(vault);
                self.session.slot = slot;
                self.session.pending_wipe_confirm = false;
                self.session.status_message = self
                    .text(
                        "خزانه رمزنگاری‌شده SQLCipher با موفقیت باز شد.",
                        "Encrypted SQLCipher vault opened successfully.",
                    )
                    .to_owned();
                self.state.screen = AppScreen::Dashboard;
            }
            Err(e) => {
                self.session.status_message = format!("SQLCipher open failed: {e}");
            }
        }
        cx.notify();
    }

    fn set_pin_and_lock(&mut self, cx: &mut Context<Self>) {
        let pin = self.pin_setup_input.read(cx).value().to_string();
        match hash_local_pin(&SecretString::from(pin)) {
            Ok(hash) => {
                self.session.pin_hash = Some(hash);
                self.session.pin_locked = true;
                self.session.status_message = self
                    .text(
                        "رمز محلی Argon2id فعال و برنامه قفل شد.",
                        "Argon2id PIN set and locked.",
                    )
                    .to_owned();
            }
            Err(e) => {
                self.session.status_message = e;
            }
        }
        cx.notify();
    }

    fn unlock_pin(&mut self, cx: &mut Context<Self>) {
        let Some(ref stored) = self.session.pin_hash else {
            self.session.pin_locked = false;
            cx.notify();
            return;
        };
        let candidate = self.pin_unlock_input.read(cx).value().to_string();
        match verify_local_pin(&SecretString::from(candidate), stored) {
            Ok(true) => {
                self.session.pin_locked = false;
                self.session.status_message.clear();
            }
            _ => {
                self.session.status_message = self
                    .text("رمز واردشده نادرست است.", "Invalid PIN.")
                    .to_owned();
            }
        }
        cx.notify();
    }

    fn request_logout(&mut self, cx: &mut Context<Self>) {
        let Some(ref vault) = self.session.vault else {
            return;
        };
        match check_voluntary_logout(vault) {
            Ok(LogoutCheck::SafeToWipe) => {
                self.execute_wipe_vault();
            }
            Ok(LogoutCheck::WarnUnsynced { pending_ops }) => {
                self.session.pending_wipe_confirm = true;
                self.session.status_message = format!(
                    "{} ({pending_ops})",
                    self.text(
                        "هشدار: عملیات همگام‌نشده وجود دارد! برای حذف کامل خزانه دوباره تأیید کنید",
                        "Warning: unsynced operations exist! Confirm again to wipe vault",
                    )
                );
            }
            Err(e) => {
                self.session.status_message = e.to_string();
            }
        }
        cx.notify();
    }

    fn execute_wipe_vault(&mut self) {
        let Some(vault) = self.session.vault.take() else {
            return;
        };
        let salt_dir = self.session.base_dir.join("salts");
        match PassphraseKeyProvider::new(&salt_dir, SecretString::from("wipe-slot")) {
            Ok(provider) => match wipe_business_vault(vault, &provider, &self.session.slot) {
                Ok(()) => {
                    self.session.pending_wipe_confirm = false;
                    self.session.pin_hash = None;
                    self.session.pin_locked = false;
                    self.state.conflicts.clear();
                    self.state.sync_status = SyncStatus::Offline { pending_ops: 0 };
                    self.session.status_message = self
                        .text(
                            "خزانه محلی به‌طور کامل پاک شد.",
                            "Local vault wiped cleanly.",
                        )
                        .to_owned();
                }
                Err(e) => self.session.status_message = e.to_string(),
            },
            Err(e) => self.session.status_message = e.to_string(),
        }
    }

    fn create_person(&mut self, cx: &mut Context<Self>) {
        let Some(ref vault) = self.session.vault else {
            self.session.status_message = self
                .text(
                    "ابتدا خزانه رمزنگاری‌شده را باز کنید.",
                    "Open the encrypted vault first.",
                )
                .to_owned();
            cx.notify();
            return;
        };
        let code = self.person_code_input.read(cx).value().to_string();
        let name = self.person_name_input.read(cx).value().to_string();
        if code.trim().is_empty() || name.trim().is_empty() {
            self.session.status_message = self
                .text(
                    "کد و نام شخص الزامی است.",
                    "Person code and name are required.",
                )
                .to_owned();
            cx.notify();
            return;
        }
        match action_create_person_offline(vault, &code, &name, vec![PersonType::Customer]) {
            Ok((_id, op_id)) => {
                self.refresh_sync_badge();
                self.session.status_message = format!("Person queued offline (op={op_id})");
            }
            Err(e) => self.session.status_message = e.to_string(),
        }
        cx.notify();
    }

    fn create_product(&mut self, cx: &mut Context<Self>) {
        let Some(ref vault) = self.session.vault else {
            self.session.status_message = self
                .text(
                    "ابتدا خزانه رمزنگاری‌شده را باز کنید.",
                    "Open the encrypted vault first.",
                )
                .to_owned();
            cx.notify();
            return;
        };
        let code = self.product_code_input.read(cx).value().to_string();
        let name = self.product_name_input.read(cx).value().to_string();
        let price = self.product_price_input.read(cx).value().to_string();
        if code.trim().is_empty() || name.trim().is_empty() {
            self.session.status_message = self
                .text(
                    "کد و نام کالا الزامی است.",
                    "Product code and name are required.",
                )
                .to_owned();
            cx.notify();
            return;
        }
        match action_create_product_offline(vault, &code, &name, &price, 0) {
            Ok((_id, op_id)) => {
                self.refresh_sync_badge();
                self.session.status_message = format!("Product saved offline (op={op_id:?})");
            }
            Err(e) => self.session.status_message = e.to_string(),
        }
        cx.notify();
    }

    fn create_invoice(&mut self, cx: &mut Context<Self>) {
        let Some(ref vault) = self.session.vault else {
            self.session.status_message = self
                .text(
                    "ابتدا خزانه رمزنگاری‌شده را باز کنید.",
                    "Open the encrypted vault first.",
                )
                .to_owned();
            cx.notify();
            return;
        };
        let amount = self.invoice_amount_input.read(cx).value().to_string();
        let today = Utc::now().date_naive().to_string();
        match action_create_invoice_offline(vault, "fy-default", "IRR", &today, &amount, 0) {
            Ok((_id, prov)) => {
                let money = parse_money_field(&amount, 0).unwrap_or_default();
                self.session.last_receipt =
                    format_offline_receipt(self.state.locale, &prov, false, money);
                self.refresh_sync_badge();
                self.session.status_message = format!("Offline invoice posted: {prov}");
            }
            Err(e) => self.session.status_message = e.to_string(),
        }
        cx.notify();
    }

    fn validate_journal(&mut self, cx: &mut Context<Self>) {
        let dr = self.journal_debit_input.read(cx).value().to_string();
        let cr = self.journal_credit_input.read(cx).value().to_string();
        let lines = vec![
            ("1101".to_owned(), dr, String::new()),
            ("4101".to_owned(), String::new(), cr),
        ];
        self.session.journal_status = match validate_manual_journal_lines(&lines) {
            Ok((d, c)) => format!(
                "{} ({} = {})",
                self.text("سند تراز است", "Journal balanced"),
                d.to_normalized_string(),
                c.to_normalized_string()
            ),
            Err(e) => format!("ERROR: {e}"),
        };
        cx.notify();
    }

    fn export_csv(&mut self, cx: &mut Context<Self>) {
        let Some(ref vault) = self.session.vault else {
            self.session.status_message = self
                .text(
                    "ابتدا خزانه رمزنگاری‌شده را باز کنید.",
                    "Open the encrypted vault first.",
                )
                .to_owned();
            cx.notify();
            return;
        };
        match action_export_documents_csv(vault, "hesabix-documents.csv") {
            Ok((filename, csv)) => {
                self.session.last_csv = csv;
                self.session.status_message = format!("Exported formula-safe CSV: {filename}");
            }
            Err(e) => self.session.status_message = e.to_string(),
        }
        cx.notify();
    }

    fn refresh_sync_badge(&mut self) {
        if let Some(ref vault) = self.session.vault {
            let pending = local_repo::pending_outbox_count(vault).unwrap_or(0);
            let conflicts = local_repo::list_open_local_conflicts(vault).unwrap_or_default();
            self.state.sync_status = if !conflicts.is_empty() {
                SyncStatus::ConflictsPending {
                    count: conflicts.len(),
                }
            } else if pending > 0 {
                SyncStatus::Offline {
                    pending_ops: pending.max(0),
                }
            } else {
                SyncStatus::OnlineIdle {
                    last_sync_at: Some(Utc::now()),
                }
            };
            self.state.conflicts = conflicts;
        }
    }

    fn trigger_sync(&mut self, cx: &mut Context<Self>) {
        let Some(vault) = self.session.vault.clone() else {
            self.session.status_message = self
                .text(
                    "ابتدا خزانه رمزنگاری‌شده را باز کنید.",
                    "Open the encrypted vault first.",
                )
                .to_owned();
            cx.notify();
            return;
        };
        if self.sync_in_flight {
            return;
        }
        let server_url = self.server_url_input.read(cx).value().to_string();
        let token = self.token_input.read(cx).value().to_string();
        if !is_allowed_external_url(&server_url) {
            self.session.status_message = self
                .text(
                    "آدرس سرور باید https:// معتبر و غیر لوپ‌بک باشد.",
                    "Server URL must be a valid non-loopback https:// endpoint.",
                )
                .to_owned();
            cx.notify();
            return;
        }
        if token.trim().is_empty() {
            self.session.status_message = self
                .text("توکن دسترسی الزامی است.", "Access token is required.")
                .to_owned();
            cx.notify();
            return;
        }
        self.sync_in_flight = true;
        self.state.sync_status = SyncStatus::Syncing {
            pushed: 0,
            pulled: 0,
        };
        cx.notify();

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let outcome = (|| -> Result<hesabix_sync::engine::SyncCycleReport, String> {
                let client =
                    HttpSyncClient::new(server_url.trim(), SecretString::from(token.trim()))
                        .map_err(|e| e.to_string())?;
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| e.to_string())?;
                rt.block_on(run_sync_cycle(&vault, &client))
                    .map_err(|e| e.to_string())
            })();
            let _ = tx.send(outcome);
        });

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { rx.recv().map_err(|e| e.to_string()) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.sync_in_flight = false;
                match res {
                    Ok(Ok(report)) => {
                        app.state.sync_status = if report.conflicted > 0 {
                            SyncStatus::ConflictsPending {
                                count: report.conflicted,
                            }
                        } else {
                            SyncStatus::OnlineIdle {
                                last_sync_at: Some(Utc::now()),
                            }
                        };
                        app.session.status_message = format!(
                            "Sync OK — pushed={}, pulled={}, conflicts={}",
                            report.pushed_ok, report.pulled, report.conflicted
                        );
                        app.refresh_sync_badge();
                    }
                    Ok(Err(e)) | Err(e) => {
                        let pending = app
                            .session
                            .vault
                            .as_ref()
                            .and_then(|v| local_repo::pending_outbox_count(v).ok())
                            .unwrap_or(0)
                            .max(0);
                        app.state.sync_status = SyncStatus::Offline {
                            pending_ops: pending,
                        };
                        app.session.status_message = format!("Sync offline/error: {e}");
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn resolve_conflict(
        &mut self,
        conflict_id: String,
        strategy: ConflictResolution,
        cx: &mut Context<Self>,
    ) {
        let Some(ref vault) = self.session.vault else {
            return;
        };
        if matches!(strategy, ConflictResolution::ExportPayload)
            && let Ok(list) = local_repo::list_open_local_conflicts(vault)
            && let Some(c) = list.into_iter().find(|c| c.id.to_string() == conflict_id)
            && let Ok(bundle) = export_conflict_bundle(&c)
        {
            self.session.last_csv = bundle;
        }
        match action_resolve_conflict(vault, &conflict_id, strategy) {
            Ok(()) => {
                self.session.status_message = format!("Conflict resolved: {conflict_id}");
                self.refresh_sync_badge();
            }
            Err(e) => self.session.status_message = e.to_string(),
        }
        cx.notify();
    }

    fn render_kpi_card(&self, label: &str, value: i64, accent_hex: u32) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_4()
            .min_w(px(150.0))
            .rounded_lg()
            .border_1()
            .border_color(rgb(0x334155))
            .bg(rgb(0x1e293b))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(0x94a3b8))
                    .child(label.to_owned()),
            )
            .child(
                div()
                    .text_2xl()
                    .text_color(rgb(accent_hex))
                    .child(value.to_string()),
            )
    }

    fn render_active_screen(&self, cx: &mut Context<Self>) -> impl IntoElement {
        match self.state.screen {
            AppScreen::Auth | AppScreen::BusinessSwitcher => {
                let pending_confirm = self.session.pending_wipe_confirm;
                let vault_open = self.session.vault.is_some();
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .max_w(px(560.0))
                    .child(div().text_xl().child(self.text(
                        "ورود، خزانه رمزنگاری‌شده SQLCipher و قفل PIN",
                        "Auth, Encrypted SQLCipher Vault & PIN Lock",
                    )))
                    .child(Input::new(&self.passphrase_input))
                    .child(Input::new(&self.slot_input))
                    .child(
                        Button::new("open-vault")
                            .label(
                                self.text(
                                    "باز کردن / ساخت خزانه امن",
                                    "Open / Create Encrypted Vault",
                                ),
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.open_vault(cx))),
                    )
                    .child(Input::new(&self.pin_setup_input))
                    .child(
                        Button::new("set-pin")
                            .outline()
                            .label(
                                self.text("ثبت رمز محلی Argon2id و قفل", "Set Argon2id PIN & Lock"),
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.set_pin_and_lock(cx))),
                    )
                    .when(vault_open, |d| {
                        d.child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    Button::new("check-logout")
                                        .outline()
                                        .label(
                                            self.text("خروج ایمن و پاک‌سازی", "Safe Logout & Wipe"),
                                        )
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.request_logout(cx)),
                                        ),
                                )
                                .when(pending_confirm, |row| {
                                    row.child(
                                        Button::new("confirm-wipe")
                                            .label(self.text(
                                                "تأیید نهایی حذف خزانه",
                                                "Confirm Wipe Anyway",
                                            ))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.execute_wipe_vault();
                                                cx.notify();
                                            })),
                                    )
                                }),
                        )
                    })
                    .into_any_element()
            }
            AppScreen::Dashboard => {
                let counts = self
                    .session
                    .vault
                    .as_ref()
                    .and_then(|v| local_repo::local_dashboard_counts(v).ok())
                    .unwrap_or_default();
                let docs = self
                    .session
                    .vault
                    .as_ref()
                    .and_then(|v| local_repo::list_documents_local(v, 10).ok())
                    .unwrap_or_default();
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(div().text_xl().child(self.text(
                                "داشبورد آفلاین (GPUI 0.3 Native)",
                                "Offline Dashboard (GPUI 0.3 Native)",
                            )))
                            .child(div().text_sm().text_color(rgb(0x14b8a6)).child(format!(
                                "{} {}",
                                self.text("تاریخ شمسی:", "Jalali:"),
                                jalali_today_str()
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .child(self.render_kpi_card(
                                self.text("اشخاص", "Persons"),
                                counts.persons,
                                0x14b8a6,
                            ))
                            .child(self.render_kpi_card(
                                self.text("کالاها", "Products"),
                                counts.products,
                                0x38bdf8,
                            ))
                            .child(self.render_kpi_card(
                                self.text("اسناد", "Documents"),
                                counts.documents,
                                0xa78bfa,
                            ))
                            .child(self.render_kpi_card(
                                self.text("صف همگام‌سازی", "Pending Ops"),
                                counts.pending_outbox,
                                0xf59e0b,
                            ))
                            .child(self.render_kpi_card(
                                self.text("تعارض‌های باز", "Open Conflicts"),
                                counts.open_conflicts,
                                0xef4444,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_base()
                                    .child(self.text("آخرین اسناد محلی", "Recent Local Documents")),
                            )
                            .children(docs.into_iter().map(|d| {
                                let code_badge = d
                                    .code
                                    .or(d.provisional_code)
                                    .unwrap_or_else(|| d.id.clone());
                                div()
                                    .flex()
                                    .justify_between()
                                    .p_2()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(0x334155))
                                    .child(format!("{code_badge} — {}", d.document_date))
                                    .child(format!("{} [{}]", d.total_display, d.sync_state))
                            })),
                    )
                    .into_any_element()
            }
            AppScreen::Persons => {
                let query = self.person_search_input.read(cx).value().to_string();
                let rows = self
                    .session
                    .vault
                    .as_ref()
                    .and_then(|v| {
                        if query.trim().is_empty() {
                            local_repo::list_persons_local(v, 30).ok()
                        } else {
                            local_repo::search_persons_fts(v, &query, 30).ok()
                        }
                    })
                    .unwrap_or_default();
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div().text_xl().child(
                            self.text("اشخاص (جستجوی سریع FTS5)", "Persons (ZWNJ-Folded FTS5)"),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(160.0))
                                    .child(Input::new(&self.person_code_input)),
                            )
                            .child(
                                div()
                                    .w(px(260.0))
                                    .child(Input::new(&self.person_name_input)),
                            )
                            .child(
                                Button::new("add-person")
                                    .label(self.text("ثبت آفلاین شخص", "Add Offline"))
                                    .on_click(cx.listener(|this, _, _, cx| this.create_person(cx))),
                            ),
                    )
                    .child(Input::new(&self.person_search_input))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(rows.into_iter().map(|(_id, code, name, sync)| {
                                div()
                                    .flex()
                                    .justify_between()
                                    .p_2()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(0x334155))
                                    .child(format!("{code} — {name}"))
                                    .child(sync)
                            })),
                    )
                    .into_any_element()
            }
            AppScreen::Products => {
                let query = self.product_search_input.read(cx).value().to_string();
                let rows = self
                    .session
                    .vault
                    .as_ref()
                    .and_then(|v| {
                        if query.trim().is_empty() {
                            local_repo::list_products_local(v, 30).ok()
                        } else {
                            local_repo::search_products_fts(v, &query, 30)
                                .ok()
                                .map(|ps| {
                                    ps.into_iter()
                                        .map(|(id, code, name, price)| {
                                            (id, code, name, price, "local".to_owned())
                                        })
                                        .collect()
                                })
                        }
                    })
                    .unwrap_or_default();
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_xl().child(self.text(
                        "کالاها و خدمات (Decimal دقیق)",
                        "Products & Services (Exact Decimal)",
                    )))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(140.0))
                                    .child(Input::new(&self.product_code_input)),
                            )
                            .child(
                                div()
                                    .w(px(220.0))
                                    .child(Input::new(&self.product_name_input)),
                            )
                            .child(
                                div()
                                    .w(px(180.0))
                                    .child(Input::new(&self.product_price_input)),
                            )
                            .child(
                                Button::new("add-product")
                                    .label(self.text("ثبت کالا", "Save Product"))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.create_product(cx)),
                                    ),
                            ),
                    )
                    .child(Input::new(&self.product_search_input))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(rows.into_iter().map(|(_id, code, name, price, sync)| {
                                div()
                                    .flex()
                                    .justify_between()
                                    .p_2()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(0x334155))
                                    .child(format!("{code} — {name}"))
                                    .child(format!("{price} [{sync}]"))
                            })),
                    )
                    .into_any_element()
            }
            AppScreen::Invoices | AppScreen::QuickSale => {
                let receipt = self.session.last_receipt.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .max_w(px(620.0))
                    .child(div().text_xl().child(self.text(
                        "فروش سریع و فاکتور آفلاین (OFF-...)",
                        "Quick Sale POS & Offline Invoice",
                    )))
                    .child(Input::new(&self.invoice_amount_input))
                    .child(
                        Button::new("post-invoice")
                            .label(self.text("ثبت فاکتور آفلاین", "Post Offline Invoice"))
                            .on_click(cx.listener(|this, _, _, cx| this.create_invoice(cx))),
                    )
                    .when(!receipt.is_empty(), |d| {
                        d.child(
                            div()
                                .p_3()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(0xb45309))
                                .child(receipt),
                        )
                    })
                    .into_any_element()
            }
            AppScreen::JournalDocs | AppScreen::Reports => {
                let jstatus = self.session.journal_status.clone();
                let csv = self.session.last_csv.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().text_xl().child(self.text(
                        "اسناد حسابداری و خروجی CSV امن",
                        "Double-Entry Journal & Formula-Safe CSV",
                    )))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(180.0))
                                    .child(Input::new(&self.journal_debit_input)),
                            )
                            .child(
                                div()
                                    .w(px(180.0))
                                    .child(Input::new(&self.journal_credit_input)),
                            )
                            .child(
                                Button::new("check-journal")
                                    .label(self.text("بررسی تراز سند", "Check Balance"))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.validate_journal(cx)),
                                    ),
                            )
                            .child(
                                Button::new("export-csv")
                                    .outline()
                                    .label(self.text("تولید CSV امن", "Export Safe CSV"))
                                    .on_click(cx.listener(|this, _, _, cx| this.export_csv(cx))),
                            ),
                    )
                    .when(!jstatus.is_empty(), |d| d.child(jstatus))
                    .when(!csv.is_empty(), |d| {
                        d.child(
                            div()
                                .p_3()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(0x334155))
                                .child(csv),
                        )
                    })
                    .into_any_element()
            }
            AppScreen::SettingsSync => div()
                .flex()
                .flex_col()
                .gap_3()
                .max_w(px(620.0))
                .child(div().text_xl().child(self.text(
                    "تنظیمات سرور و همگام‌سازی HTTPS",
                    "Server Settings & HTTPS Delta Sync",
                )))
                .child(Input::new(&self.server_url_input))
                .child(Input::new(&self.token_input))
                .child(
                    Button::new("sync-now-settings")
                        .label(self.text("همگام‌سازی فوری", "Trigger Sync Cycle"))
                        .on_click(cx.listener(|this, _, _, cx| this.trigger_sync(cx))),
                )
                .into_any_element(),
            other => {
                let heading = other
                    .title_key()
                    .map_or(MessageKey::AppTitle.text(self.state.locale), |k| {
                        k.text(self.state.locale)
                    });
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_xl().child(heading))
                    .child(self.text(
                        "آماده کار در حالت آفلاین با رمزنگاری SQLCipher و موتور همگام‌سازی Rust.",
                        "Ready for offline-first operation with SQLCipher encryption and Rust sync engine.",
                    ))
                    .into_any_element()
            }
        }
    }
}

impl Render for HesabixDesktopApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = self.state.locale;
        let is_rtl = locale == Locale::Fa;
        let banner = self.state.sync_banner_text();
        let active_screen = self.state.screen;
        let conflicts = self.state.conflicts.clone();
        let bg = cx.theme().background;
        let fg = cx.theme().foreground;

        if self.session.pin_locked && self.session.pin_hash.is_some() {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .size_full()
                .gap_3()
                .bg(bg)
                .text_color(fg)
                .font_family(APP_FONT_FAMILY)
                .child(
                    div()
                        .text_2xl()
                        .font_family(APP_FONT_FAMILY_SEMIBOLD)
                        .child(MessageKey::AppTitle.text(locale)),
                )
                .child(div().w(px(320.0)).child(Input::new(&self.pin_unlock_input)))
                .child(
                    Button::new("unlock-btn")
                        .label(self.text("باز کردن قفل", "Unlock"))
                        .on_click(cx.listener(|this, _, _, cx| this.unlock_pin(cx))),
                )
                .when(!self.session.status_message.is_empty(), |d| {
                    d.child(self.session.status_message.clone())
                })
                .into_any_element();
        }

        let sidebar = div()
            .flex()
            .flex_col()
            .w(px(230.0))
            .p_3()
            .gap_1()
            .border_1()
            .border_color(rgb(0x334155))
            .bg(rgb(0x0f172a))
            .child(
                div()
                    .text_lg()
                    .font_family(APP_FONT_FAMILY_SEMIBOLD)
                    .text_color(rgb(0x14b8a6))
                    .pb_2()
                    .child(MessageKey::AppTitle.text(locale)),
            )
            .child(
                Button::new("nav-auth")
                    .small()
                    .outline()
                    .label(self.text("ورود و قفل", "Auth & Vault"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.state.screen = AppScreen::Auth;
                        cx.notify();
                    })),
            )
            .children(NAV_SCREENS.into_iter().filter_map(|screen| {
                let key = screen.title_key()?;
                let is_active = active_screen == screen;
                let id = format!("nav-{}", key.text(Locale::En));
                let btn = Button::new(id)
                    .small()
                    .label(key.text(locale))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.screen = screen;
                        cx.notify();
                    }));
                let btn = if is_active { btn } else { btn.outline() };
                Some(btn)
            }));

        let header = div()
            .flex()
            .justify_between()
            .items_center()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(rgb(0x334155))
            .bg(rgb(0x1e293b))
            .child(div().text_sm().child(banner))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("toggle-lang")
                            .small()
                            .outline()
                            .label(if is_rtl { "EN" } else { "فا" })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.locale = match this.state.locale {
                                    Locale::Fa => Locale::En,
                                    Locale::En => Locale::Fa,
                                };
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("toggle-conflicts")
                            .small()
                            .outline()
                            .label(format!(
                                "{} ({})",
                                self.text("تعارض‌ها", "Conflicts"),
                                conflicts.len()
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.conflict_drawer_open = !this.conflict_drawer_open;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("sync-header")
                            .small()
                            .label(self.text("همگام‌سازی", "Sync Now"))
                            .on_click(cx.listener(|this, _, _, cx| this.trigger_sync(cx))),
                    ),
            );

        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .p_4()
            .gap_4()
            .child(header)
            .when(!self.session.status_message.is_empty(), |d| {
                d.child(
                    div()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(0x0f766e))
                        .text_sm()
                        .child(self.session.status_message.clone()),
                )
            })
            .child(self.render_active_screen(cx))
            .when(self.conflict_drawer_open, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .p_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(rgb(0xb45309))
                        .child(self.text("صف بررسی تعارض‌ها", "Conflict Review Queue"))
                        .children(conflicts.into_iter().map(|c| {
                            let cid = c.id.to_string();
                            let cid1 = cid.clone();
                            let cid2 = cid.clone();
                            let cid3 = cid.clone();
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .gap_2()
                                .child(format!(
                                    "{} / {} — {}",
                                    c.entity_type, c.entity_id, c.message
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .gap_1()
                                        .child(
                                            Button::new(format!("cs-{cid}"))
                                                .small()
                                                .outline()
                                                .label("Accept Server")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.resolve_conflict(
                                                        cid1.clone(),
                                                        ConflictResolution::AcceptServer,
                                                        cx,
                                                    );
                                                })),
                                        )
                                        .child(
                                            Button::new(format!("cl-{cid}"))
                                                .small()
                                                .outline()
                                                .label("Resubmit")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.resolve_conflict(
                                                        cid2.clone(),
                                                        ConflictResolution::RebaseAndResubmit,
                                                        cx,
                                                    );
                                                })),
                                        )
                                        .child(
                                            Button::new(format!("ce-{cid}"))
                                                .small()
                                                .outline()
                                                .label("Export")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.resolve_conflict(
                                                        cid3.clone(),
                                                        ConflictResolution::ExportPayload,
                                                        cx,
                                                    );
                                                })),
                                        ),
                                )
                        })),
                )
            });

        let root = div()
            .flex()
            .size_full()
            .bg(bg)
            .text_color(fg)
            .font_family(APP_FONT_FAMILY);
        let root = if is_rtl {
            root.flex_row_reverse()
        } else {
            root.flex_row()
        };
        let _ = CalendarType::Jalali;
        root.child(sidebar).child(body).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{FONT_GHEYCHI_FA_REGULAR, FONT_GHEYCHI_FA_SEMIBOLD, default_data_dir};

    #[test]
    fn default_data_dir_is_non_empty() {
        assert!(!default_data_dir().as_os_str().is_empty());
    }

    #[test]
    fn bundled_gheychi_fa_fonts_are_valid_ttf() {
        for bytes in [FONT_GHEYCHI_FA_REGULAR, FONT_GHEYCHI_FA_SEMIBOLD] {
            assert!(
                bytes.len() > 100_000,
                "unexpected font size: {}",
                bytes.len()
            );
            assert_eq!(bytes.get(0..4), Some([0x00, 0x01, 0x00, 0x00].as_slice()));
        }
    }
}
