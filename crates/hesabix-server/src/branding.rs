//! White-label branding HTTP endpoints (`/api/v2/branding*`, `/api/v2/businesses/branding*`)
//! and self-hosted, zero-CDN web portal (`GET /`, `GET /assets/web-portal.js`).

use crate::error::AppError;
use crate::extractors::{RequestMeta, Tenant};
use crate::state::AppState;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use chrono::{DateTime, Utc};
use hesabix_core::rbac::PermissionFlag;
use hesabix_db_pg::{TenantTx, repos};
use hesabix_proto::branding::{
    BrandingDto, UpdateBrandingRequest, validate_brand_name, validate_logo_bytes,
};
use hesabix_proto::envelope::ApiSuccess;
use hesabix_proto::i18n::MessageKey;

const WEB_PORTAL_CSP: &str = "default-src 'self'; img-src 'self' data: blob:; style-src 'unsafe-inline'; script-src 'self'; base-uri 'none'; frame-ancestors 'none'";

/// Escapes arbitrary text for safe HTML element and attribute interpolation.
#[must_use]
pub fn html_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Resolves effective instance-wide branding (DB singleton -> env fallback).
pub async fn resolve_instance_branding(
    state: &AppState,
) -> (
    String,
    Option<String>,
    Option<Vec<u8>>,
    Option<DateTime<Utc>>,
) {
    match tokio::time::timeout(
        std::time::Duration::from_secs(3),
        repos::get_instance_branding(&state.db),
    )
    .await
    {
        Ok(Ok(Some(row))) => (
            row.brand_name,
            row.logo_mime,
            row.logo_bytes,
            Some(row.updated_at),
        ),
        Ok(Ok(None)) => (
            state.default_branding.brand_name.clone(),
            state.default_branding.logo_mime.clone(),
            state.default_branding.logo_bytes.clone(),
            None,
        ),
        Ok(Err(err)) => {
            tracing::warn!(error = %err, "instance_branding read failed; falling back to default");
            (
                state.default_branding.brand_name.clone(),
                state.default_branding.logo_mime.clone(),
                state.default_branding.logo_bytes.clone(),
                None,
            )
        }
        Err(_) => {
            tracing::warn!("instance_branding read timed out; falling back to default");
            (
                state.default_branding.brand_name.clone(),
                state.default_branding.logo_mime.clone(),
                state.default_branding.logo_bytes.clone(),
                None,
            )
        }
    }
}

/// Resolves effective brand name for report exports inside an active tenant transaction.
pub async fn resolve_effective_brand_name(state: &AppState, tx: &mut TenantTx<'_>) -> String {
    resolve_effective_branding(state, tx).await.0
}

/// Resolves effective brand name and optional raster logo `(mime, bytes)` for
/// report exports inside an active tenant transaction, falling back to instance
/// branding whenever tenant-level overrides are unset.
pub async fn resolve_effective_branding(
    state: &AppState,
    tx: &mut TenantTx<'_>,
) -> (String, Option<(String, Vec<u8>)>) {
    let (inst_name, inst_mime, inst_bytes, _) = resolve_instance_branding(state).await;
    let (mut name, mut logo_mime, mut logo_bytes) = (inst_name, inst_mime, inst_bytes);
    if let Ok(Some(row)) = repos::get_business_branding(tx).await {
        if !row.brand_name.trim().is_empty() {
            name = row.brand_name;
        }
        if let (Some(mime), Some(bytes)) = (row.logo_mime, row.logo_bytes)
            && !bytes.is_empty()
        {
            logo_mime = Some(mime);
            logo_bytes = Some(bytes);
        }
    }
    let logo = match (logo_mime, logo_bytes) {
        (Some(mime), Some(bytes)) if !bytes.is_empty() => Some((mime, bytes)),
        _ => None,
    };
    (name, logo)
}

fn to_dto(
    brand_name: String,
    logo_mime: Option<String>,
    logo_bytes: Option<Vec<u8>>,
    logo_url_path: &str,
    updated_at: Option<DateTime<Utc>>,
) -> BrandingDto {
    let has_logo = logo_mime.is_some() && logo_bytes.as_ref().is_some_and(|b| !b.is_empty());
    let logo_base64 = if has_logo {
        logo_bytes.as_deref().map(|b| BASE64_STANDARD.encode(b))
    } else {
        None
    };
    BrandingDto {
        brand_name,
        logo_mime: if has_logo { logo_mime } else { None },
        logo_base64,
        logo_url: has_logo.then(|| logo_url_path.to_owned()),
        updated_at,
    }
}

fn logo_binary_response(logo_mime: Option<String>, logo_bytes: Option<Vec<u8>>) -> Response {
    let (Some(mime), Some(bytes)) = (logo_mime, logo_bytes) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if bytes.is_empty() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let content_type = match mime.as_str() {
        "image/png" => "image/png",
        "image/jpeg" => "image/jpeg",
        "image/webp" => "image/webp",
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let mut resp = (StatusCode::OK, bytes).into_response();
    resp.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=300"),
    );
    resp
}

struct ParsedBrandingUpdate {
    brand_name: String,
    logo: Option<(String, Vec<u8>)>,
    keep_existing: bool,
}

fn parse_update_branding_req(req: &UpdateBrandingRequest) -> Result<ParsedBrandingUpdate, String> {
    let clean_name = validate_brand_name(&req.brand_name).map_err(str::to_owned)?;
    if req.clear_logo {
        return Ok(ParsedBrandingUpdate {
            brand_name: clean_name,
            logo: None,
            keep_existing: false,
        });
    }
    if let Some(ref raw_b64) = req.logo_base64 {
        let trimmed = raw_b64.trim();
        if trimmed.is_empty() {
            return Ok(ParsedBrandingUpdate {
                brand_name: clean_name,
                logo: None,
                keep_existing: true,
            });
        }
        let stripped = match trimmed.find(";base64,") {
            Some(idx) if trimmed.starts_with("data:") => &trimmed[idx + 8..],
            _ => trimmed,
        };
        let bytes = BASE64_STANDARD
            .decode(stripped)
            .map_err(|e| format!("invalid base64 logo payload: {e}"))?;
        let mime = validate_logo_bytes(req.logo_mime.as_deref(), &bytes).map_err(str::to_owned)?;
        Ok(ParsedBrandingUpdate {
            brand_name: clean_name,
            logo: Some((mime.to_owned(), bytes)),
            keep_existing: false,
        })
    } else {
        Ok(ParsedBrandingUpdate {
            brand_name: clean_name,
            logo: None,
            keep_existing: true,
        })
    }
}

/// Public endpoint returning effective instance-wide branding metadata and optional logo.
#[utoipa::path(get, path = "/api/v2/branding", responses((status = 200, body = BrandingDto)))]
pub(crate) async fn get_instance_branding_handler(
    State(state): State<AppState>,
    meta: RequestMeta,
) -> Json<ApiSuccess<BrandingDto>> {
    let (brand_name, logo_mime, logo_bytes, updated_at) = resolve_instance_branding(&state).await;
    let dto = to_dto(
        brand_name,
        logo_mime,
        logo_bytes,
        "/api/v2/branding/logo",
        updated_at,
    );
    Json(ApiSuccess::new(dto, meta.request_id))
}

/// Public endpoint streaming the validated binary instance logo (`PNG`/`JPEG`/`WebP`).
pub(crate) async fn get_instance_logo_handler(State(state): State<AppState>) -> Response {
    let (_name, logo_mime, logo_bytes, _updated) = resolve_instance_branding(&state).await;
    logo_binary_response(logo_mime, logo_bytes)
}

/// Updates instance-wide branding (requires `ManageBusiness` on active tenant).
#[utoipa::path(put, path = "/api/v2/branding", request_body = UpdateBrandingRequest, responses((status = 200, body = BrandingDto)))]
pub(crate) async fn update_instance_branding_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<UpdateBrandingRequest>,
) -> Result<Json<ApiSuccess<BrandingDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let parsed = parse_update_branding_req(&req).map_err(|msg| {
        AppError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_BRANDING",
            MessageKey::ValidationError,
            msg,
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    let logo_ref = parsed
        .logo
        .as_ref()
        .map(|(m, b)| (m.as_str(), b.as_slice()));
    let saved = repos::upsert_instance_branding(
        &state.db,
        &parsed.brand_name,
        logo_ref,
        parsed.keep_existing,
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let dto = to_dto(
        saved.brand_name,
        saved.logo_mime,
        saved.logo_bytes,
        "/api/v2/branding/logo",
        Some(saved.updated_at),
    );
    Ok(Json(ApiSuccess::new(dto, tenant.meta.request_id)))
}

/// Returns effective branding for the active business (falling back to instance branding).
pub(crate) async fn get_business_branding_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Json<ApiSuccess<BrandingDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let biz_row = repos::get_business_branding(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let dto = match biz_row {
        Some(row) => {
            if row.logo_bytes.is_some() {
                to_dto(
                    row.brand_name,
                    row.logo_mime,
                    row.logo_bytes,
                    "/api/v2/businesses/branding/logo",
                    Some(row.updated_at),
                )
            } else {
                let (_inst_name, inst_mime, inst_bytes, _inst_upd) =
                    resolve_instance_branding(&state).await;
                to_dto(
                    row.brand_name,
                    inst_mime,
                    inst_bytes,
                    "/api/v2/branding/logo",
                    Some(row.updated_at),
                )
            }
        }
        None => {
            let (name, mime, bytes, updated_at) = resolve_instance_branding(&state).await;
            to_dto(name, mime, bytes, "/api/v2/branding/logo", updated_at)
        }
    };
    Ok(Json(ApiSuccess::new(dto, tenant.meta.request_id)))
}

/// Streams the active business binary logo (falling back to instance logo).
pub(crate) async fn get_business_logo_handler(
    State(state): State<AppState>,
    tenant: Tenant,
) -> Result<Response, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::Join)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let biz_row = repos::get_business_branding(&mut tx)
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    if let Some(row) = biz_row
        && row.logo_bytes.is_some()
    {
        return Ok(logo_binary_response(row.logo_mime, row.logo_bytes));
    }
    let (_name, logo_mime, logo_bytes, _updated) = resolve_instance_branding(&state).await;
    Ok(logo_binary_response(logo_mime, logo_bytes))
}

/// Updates per-business branding override (requires `ManageBusiness`).
pub(crate) async fn update_business_branding_handler(
    State(state): State<AppState>,
    tenant: Tenant,
    Json(req): Json<UpdateBrandingRequest>,
) -> Result<Json<ApiSuccess<BrandingDto>>, AppError> {
    tenant
        .ctx
        .require(PermissionFlag::ManageBusiness)
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let parsed = parse_update_branding_req(&req).map_err(|msg| {
        AppError::new(
            StatusCode::BAD_REQUEST,
            "INVALID_BRANDING",
            MessageKey::ValidationError,
            msg,
            &tenant.meta.request_id,
            tenant.meta.locale,
        )
    })?;
    let logo_ref = parsed
        .logo
        .as_ref()
        .map(|(m, b)| (m.as_str(), b.as_slice()));
    let mut tx = tenant
        .ctx
        .begin_tx(&state.db)
        .await
        .map_err(|e| AppError::from_auth(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let saved = repos::upsert_business_branding(
        &mut tx,
        &parsed.brand_name,
        logo_ref,
        parsed.keep_existing,
    )
    .await
    .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    tx.commit()
        .await
        .map_err(|e| AppError::from_db(e, &tenant.meta.request_id, tenant.meta.locale))?;
    let dto = to_dto(
        saved.brand_name,
        saved.logo_mime,
        saved.logo_bytes,
        "/api/v2/businesses/branding/logo",
        Some(saved.updated_at),
    );
    Ok(Json(ApiSuccess::new(dto, tenant.meta.request_id)))
}

/// Self-hosted RTL/LTR white-label web portal (`GET /`) with zero external CDNs or inline JS.
pub(crate) async fn web_portal_html_handler(State(state): State<AppState>) -> Response {
    let (brand_name, logo_mime, logo_bytes, _updated_at) = resolve_instance_branding(&state).await;
    let escaped_brand = html_escape(&brand_name);
    let has_logo = logo_mime.is_some() && logo_bytes.as_ref().is_some_and(|b| !b.is_empty());
    let favicon_tag = if has_logo {
        r#"<link id="brand-favicon" rel="icon" href="/api/v2/branding/logo">"#
    } else {
        r#"<link id="brand-favicon" rel="icon" href="data:,">"#
    };
    let logo_img_style = if has_logo {
        "display:block"
    } else {
        "display:none"
    };
    let logo_fallback_style = if has_logo {
        "display:none"
    } else {
        "display:flex"
    };
    let initial_letter = html_escape(
        &brand_name
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "H".to_owned()),
    );

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="fa" dir="rtl">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{escaped_brand}</title>
  {favicon_tag}
  <style>
    :root {{
      --bg: #0b1220;
      --surface: #111b2e;
      --border: #22324f;
      --text: #e2e8f0;
      --muted: #94a3b8;
      --accent: #14b8a6;
      --accent-dark: #0f766e;
      --danger: #f43f5e;
      --radius: 16px;
    }}
    * {{ box-sizing: border-box; }}
    body {{
      margin: 0;
      font-family: system-ui, -apple-system, "Segoe UI", Tahoma, sans-serif;
      background: radial-gradient(circle at top right, #12263f, var(--bg) 55%);
      color: var(--text);
      min-height: 100vh;
    }}
    .wrap {{ max-width: 1060px; margin: 0 auto; padding: 20px; }}
    header {{
      display: flex; align-items: center; justify-content: space-between; gap: 14px;
      background: var(--surface); border: 1px solid var(--border); border-radius: var(--radius);
      padding: 14px 18px; margin-bottom: 18px; flex-wrap: wrap;
    }}
    .brand {{ display: flex; align-items: center; gap: 12px; }}
    .logo-img {{ width: 46px; height: 46px; border-radius: 12px; object-fit: cover; border: 1px solid var(--border); }}
    .logo-fallback {{
      width: 46px; height: 46px; border-radius: 12px;
      background: linear-gradient(135deg, #0f766e, #14b8a6);
      color: #fff; font-weight: 700; font-size: 20px;
      align-items: center; justify-content: center;
    }}
    .brand-title {{ font-size: 19px; font-weight: 700; margin: 0; }}
    .muted {{ color: var(--muted); font-size: 13px; margin: 2px 0 0; }}
    .grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(310px, 1fr)); gap: 16px; }}
    .card {{
      background: var(--surface); border: 1px solid var(--border);
      border-radius: var(--radius); padding: 18px;
    }}
    h2 {{ margin: 0 0 12px; font-size: 16px; }}
    label {{ display: block; font-size: 12px; color: var(--muted); margin: 10px 0 4px; }}
    input[type=text], input[type=email], input[type=password], select {{
      width: 100%; padding: 10px 12px; border-radius: 10px;
      border: 1px solid var(--border); background: #0b1323; color: var(--text); font-size: 14px;
    }}
    input[type=file] {{ width: 100%; color: var(--muted); font-size: 13px; margin-top: 4px; }}
    .row {{ display: flex; gap: 8px; flex-wrap: wrap; align-items: center; margin-top: 12px; }}
    button, .btn-link {{
      border: none; border-radius: 10px; padding: 9px 14px; cursor: pointer;
      font-size: 13px; font-weight: 600; background: var(--accent-dark); color: #fff;
      text-decoration: none; display: inline-flex; align-items: center; gap: 6px;
    }}
    button:hover, .btn-link:hover {{ background: var(--accent); color: #052e2b; }}
    button.ghost {{ background: transparent; border: 1px solid var(--border); color: var(--text); }}
    button.danger {{ background: transparent; border: 1px solid var(--danger); color: var(--danger); }}
    .kpi-grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(120px, 1fr)); gap: 10px; margin-top: 10px; }}
    .kpi {{ background: #0b1323; border: 1px solid var(--border); border-radius: 12px; padding: 10px; }}
    .kpi-val {{ font-size: 18px; font-weight: 700; color: var(--accent); margin-top: 4px; }}
    .toast {{
      margin-bottom: 14px; padding: 10px 14px; border-radius: 10px;
      border: 1px solid var(--accent); background: rgba(20,184,166,0.12); font-size: 13px;
      display: none;
    }}
    .preview-box {{ display: flex; align-items: center; gap: 12px; margin-top: 10px; }}
    .hidden {{ display: none; }}
    .mono {{ font-family: ui-monospace, monospace; direction: ltr; unicode-bidi: isolate; }}
  </style>
</head>
<body>
  <div class="wrap">
    <header>
      <div class="brand">
        <img id="header-logo" class="logo-img" src="/api/v2/branding/logo" alt="{escaped_brand}" style="{logo_img_style}">
        <div id="header-logo-fallback" class="logo-fallback" style="{logo_fallback_style}">{initial_letter}</div>
        <div>
          <h1 id="header-brand-name" class="brand-title">{escaped_brand}</h1>
          <p id="header-subtitle" class="muted">پورتال وب و تنظیمات برند (نام + لوگو)</p>
        </div>
      </div>
      <div class="row" style="margin-top:0">
        <span id="server-url-badge" class="muted mono"></span>
        <button id="copy-url-btn" class="ghost" type="button">کپی آدرس سرور</button>
        <button id="lang-btn" class="ghost" type="button">EN</button>
        <a class="btn-link ghost" href="/api/v2/openapi.json" target="_blank" rel="noopener">OpenAPI</a>
      </div>
    </header>

    <div id="toast" class="toast" role="status"></div>

    <div class="grid">
      <section class="card" id="auth-card">
        <h2 id="auth-heading">ورود / ثبت‌نام</h2>
        <div id="auth-form-area">
          <label for="email-input" id="lbl-email">ایمیل</label>
          <input id="email-input" type="email" autocomplete="username" placeholder="owner@company.ir">
          <label for="password-input" id="lbl-password">رمز عبور</label>
          <input id="password-input" type="password" autocomplete="current-password" placeholder="••••••••">
          <div class="row">
            <button id="login-btn" type="button">ورود</button>
            <button id="register-btn" class="ghost" type="button">ثبت‌نام</button>
          </div>
        </div>
        <div id="session-area" class="hidden">
          <p id="session-user" class="muted"></p>
          <label for="biz-select" id="lbl-biz">کسب‌وکار فعال</label>
          <select id="biz-select"></select>
          <div class="row">
            <button id="logout-btn" class="danger" type="button">خروج</button>
          </div>
        </div>
        <p id="auth-note" class="muted" style="margin-top:10px">نشست شما تا ۳۰ روز با کوکی امن HttpOnly حفظ می‌شود (بدون localStorage) و تنها با دکمه خروج پاک می‌گردد.</p>
      </section>

      <section class="card" id="branding-card">
        <h2 id="brand-heading">تنظیمات برند (نام و لوگو)</h2>
        <label for="brand-scope" id="lbl-scope">دامنه اعمال</label>
        <select id="brand-scope">
          <option value="instance" id="opt-instance">برند کل سرور / وب</option>
          <option value="business" id="opt-business">برند کسب‌وکار فعال</option>
        </select>
        <label for="brand-name-input" id="lbl-brand-name">نام برند</label>
        <input id="brand-name-input" type="text" maxlength="80" value="{escaped_brand}">
        <label for="brand-logo-file" id="lbl-logo-file">فایل لوگو (PNG / JPEG / WebP — حداکثر ۲۵۶ کیلوبایت)</label>
        <input id="brand-logo-file" type="file" accept="image/png,image/jpeg,image/webp">
        <div class="preview-box">
          <img id="preview-logo" class="logo-img" src="/api/v2/branding/logo" alt="Preview" style="{logo_img_style}">
          <div id="preview-fallback" class="logo-fallback" style="{logo_fallback_style}">{initial_letter}</div>
          <span id="logo-status" class="muted"></span>
        </div>
        <div class="row">
          <button id="save-brand-btn" type="button">ذخیره برند</button>
          <button id="clear-logo-btn" class="danger" type="button">حذف لوگو</button>
        </div>
      </section>

      <section class="card" id="kpi-card">
        <h2 id="kpi-heading">خلاصه داشبورد و خروجی گزارش‌ها</h2>
        <div class="kpi-grid">
          <div class="kpi"><div class="muted" id="k-persons-lbl">اشخاص</div><div class="kpi-val" id="k-persons">—</div></div>
          <div class="kpi"><div class="muted" id="k-products-lbl">کالاها</div><div class="kpi-val" id="k-products">—</div></div>
          <div class="kpi"><div class="muted" id="k-docs-lbl">اسناد</div><div class="kpi-val" id="k-docs">—</div></div>
        </div>
        <div class="row">
          <button class="ghost export-btn" data-path="/api/v2/reports/trial-balance/export?format=xlsx" type="button">تراز XLSX</button>
          <button class="ghost export-btn" data-path="/api/v2/reports/trial-balance/export?format=pdf" type="button">تراز PDF</button>
          <button class="ghost export-btn" data-path="/api/v2/reports/pnl/export?format=csv" type="button">سود و زیان CSV</button>
          <button class="ghost export-btn" data-path="/api/v2/reports/balance-sheet/export?format=xlsx" type="button">ترازنامه XLSX</button>
          <button class="ghost export-btn" data-path="/api/v2/reports/inventory-valuation/export?format=xlsx" type="button">انبار XLSX</button>
          <button class="ghost export-btn" data-path="/api/v2/reports/vat-summary/export?format=csv" type="button">ارزش افزوده CSV</button>
        </div>
      </section>

      <section class="card" id="sync-clients-card">
        <div class="row" style="margin-top:0; justify-content:space-between">
          <h2 id="sync-clients-heading" style="margin:0">وضعیت آخرین سینک کلاینت‌ها</h2>
          <button id="refresh-clients-btn" class="ghost" type="button">به‌روزرسانی</button>
        </div>
        <div id="sync-clients-list" class="muted" style="margin-top:10px">برای مشاهدهٔ آخرین زمان سینک دستگاه‌ها وارد شوید.</div>
      </section>

      <section class="card" id="projects-plugins-card">
        <h2 id="pp-heading">پروژه‌ها، تیم و افزونه‌ها (ADR-014)</h2>
        <div class="row">
          <input id="proj-code-input" type="text" placeholder="PRJ-1" style="flex:1; min-width:90px">
          <input id="proj-name-input" type="text" placeholder="نام پروژه" style="flex:2; min-width:140px">
          <button id="create-proj-btn" type="button">ثبت پروژه</button>
        </div>
        <div class="row">
          <button id="refresh-projects-btn" class="ghost" type="button">بارگذاری پروژه‌ها</button>
          <button id="refresh-plugins-btn" class="ghost" type="button">بارگذاری افزونه‌ها</button>
        </div>
        <div id="projects-list" class="muted" style="margin-top:8px"></div>
        <div id="plugins-list" class="muted" style="margin-top:8px"></div>
      </section>

      <section class="card" id="wave-modules-card">
        <h2 id="wave-heading">ماژول‌های سازمانی (Wave 3–6)</h2>
        <p id="wave-badges" class="muted" style="margin:6px 0">مودیان • تسعیر ارز • BOM • حقوق و دستمزد • CRM • اتوماسیون طبقه‌بندی‌شده • پشتیبانی • AI / MCP</p>
        <div class="row">
          <button id="run-backup-btn" type="button">بکاپ فشرده (gzip)</button>
          <button id="refresh-notifs-btn" class="ghost" type="button">اعلانات</button>
        </div>
        <div id="wave-status" class="muted" style="margin-top:8px"></div>
      </section>

      <section class="card" id="admin-monitoring-card">
        <div class="row" style="margin-top:0; justify-content:space-between">
          <h2 id="admin-mon-heading" style="margin:0">مانیتورینگ مدیر سیستم</h2>
          <button id="refresh-admin-mon-btn" class="ghost" type="button">دریافت وضعیت</button>
        </div>
        <div id="admin-mon-output" class="muted" style="margin-top:10px">ویژهٔ کاربران سوپرادمین (RAM / Swap / کسب‌وکارها / افزونه‌ها).</div>
      </section>
    </div>
  </div>
  <script src="/assets/web-portal.js" defer></script>
</body>
</html>
"#
    );

    let mut resp = (StatusCode::OK, html).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    resp.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(WEB_PORTAL_CSP),
    );
    resp
}

const WEB_PORTAL_JS: &str = r#"(function () {
  "use strict";
  let lang = "fa";
  let accessToken = "";
  let activeBusinessId = "";
  let pendingLogoMime = null;
  let pendingLogoBase64 = null;
  let clearLogoRequested = false;

  const $ = (id) => document.getElementById(id);
  const tr = (fa, en) => (lang === "fa" ? fa : en);

  function showToast(msg) {
    const el = $("toast");
    el.textContent = msg;
    el.style.display = "block";
    window.clearTimeout(showToast._t);
    showToast._t = window.setTimeout(() => { el.style.display = "none"; }, 4500);
  }

  function applyBrandingUi(name, logoDataUrl) {
    const safeName = (name || "Hesabix").trim() || "Hesabix";
    document.title = safeName;
    $("header-brand-name").textContent = safeName;
    $("brand-name-input").value = safeName;
    const initial = Array.from(safeName)[0]?.toUpperCase() || "H";
    $("header-logo-fallback").textContent = initial;
    $("preview-fallback").textContent = initial;
    const hImg = $("header-logo");
    const pImg = $("preview-logo");
    const fav = $("brand-favicon");
    if (logoDataUrl) {
      hImg.src = logoDataUrl;
      pImg.src = logoDataUrl;
      hImg.style.display = "block";
      pImg.style.display = "block";
      $("header-logo-fallback").style.display = "none";
      $("preview-fallback").style.display = "none";
      fav.href = logoDataUrl;
    } else {
      hImg.style.display = "none";
      pImg.style.display = "none";
      $("header-logo-fallback").style.display = "flex";
      $("preview-fallback").style.display = "flex";
      fav.href = "data:,";
    }
  }

  function applyLang() {
    document.documentElement.lang = lang;
    document.documentElement.dir = lang === "fa" ? "rtl" : "ltr";
    $("lang-btn").textContent = lang === "fa" ? "EN" : "فا";
    $("header-subtitle").textContent = tr("پورتال وب و تنظیمات برند (نام + لوگو)", "Self-hosted web portal & white-label branding");
    $("copy-url-btn").textContent = tr("کپی آدرس سرور", "Copy Server URL");
    $("auth-heading").textContent = tr("ورود / ثبت‌نام", "Sign In / Register");
    $("lbl-email").textContent = tr("ایمیل", "Email");
    $("lbl-password").textContent = tr("رمز عبور", "Password");
    $("login-btn").textContent = tr("ورود", "Login");
    $("register-btn").textContent = tr("ثبت‌نام", "Register");
    $("lbl-biz").textContent = tr("کسب‌وکار فعال", "Active Business");
    $("logout-btn").textContent = tr("خروج", "Logout");
    $("auth-note").textContent = tr("نشست شما تا ۳۰ روز با کوکی امن HttpOnly حفظ می‌شود (بدون localStorage) و تنها با دکمه خروج پاک می‌گردد.", "Session persists for 30 days via secure HttpOnly refresh cookie (no localStorage) until explicit Logout.");
    $("brand-heading").textContent = tr("تنظیمات برند (نام و لوگو)", "Branding Settings (Name & Logo)");
    $("lbl-scope").textContent = tr("دامنه اعمال", "Scope");
    $("opt-instance").textContent = tr("برند کل سرور / وب", "Instance-wide / Web Portal");
    $("opt-business").textContent = tr("برند کسب‌وکار فعال", "Active Business");
    $("lbl-brand-name").textContent = tr("نام برند", "Brand Name");
    $("lbl-logo-file").textContent = tr("فایل لوگو (PNG / JPEG / WebP — حداکثر ۲۵۶ کیلوبایت)", "Logo File (PNG / JPEG / WebP — max 256 KiB)");
    $("save-brand-btn").textContent = tr("ذخیره برند", "Save Brand");
    $("clear-logo-btn").textContent = tr("حذف لوگو", "Clear Logo");
    $("kpi-heading").textContent = tr("خلاصه داشبورد و خروجی گزارش‌ها", "Dashboard KPIs & Report Exports");
    $("k-persons-lbl").textContent = tr("اشخاص", "Persons");
    $("k-products-lbl").textContent = tr("کالاها", "Products");
    $("k-docs-lbl").textContent = tr("اسناد", "Documents");
    $("sync-clients-heading").textContent = tr("وضعیت آخرین سینک کلاینت‌ها", "Connected Sync Clients");
    $("refresh-clients-btn").textContent = tr("به‌روزرسانی", "Refresh");
    $("pp-heading").textContent = tr("پروژه‌ها، تیم و افزونه‌ها (ADR-014)", "Projects, Team & Plugins (ADR-014)");
    $("create-proj-btn").textContent = tr("ثبت پروژه", "Add Project");
    $("refresh-projects-btn").textContent = tr("بارگذاری پروژه‌ها", "Load Projects");
    $("refresh-plugins-btn").textContent = tr("بارگذاری افزونه‌ها", "Load Plugins");
    $("wave-heading").textContent = tr("ماژول‌های سازمانی (Wave 3–6)", "Enterprise Modules (Waves 3–6)");
    $("run-backup-btn").textContent = tr("بکاپ فشرده (gzip)", "Run Gzip Backup");
    $("refresh-notifs-btn").textContent = tr("اعلانات", "Notifications");
    $("admin-mon-heading").textContent = tr("مانیتورینگ مدیر سیستم", "Superadmin Monitoring");
    $("refresh-admin-mon-btn").textContent = tr("دریافت وضعیت", "Load Metrics");
  }

  async function apiJson(path, opts = {}) {
    const headers = Object.assign({ "Content-Type": "application/json" }, opts.headers || {});
    if (accessToken) headers.Authorization = "Bearer " + accessToken;
    if (activeBusinessId) headers["X-Business-Id"] = activeBusinessId;
    const res = await fetch(path, Object.assign({ credentials: "same-origin" }, opts, { headers }));
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.message || ("HTTP " + res.status));
    return data.data;
  }

  async function loadBranding() {
    try {
      const scope = $("brand-scope").value;
      const path = (scope === "business" && accessToken && activeBusinessId)
        ? "/api/v2/businesses/branding"
        : "/api/v2/branding";
      const d = await apiJson(path);
      const dataUrl = (d.logo_mime && d.logo_base64)
        ? ("data:" + d.logo_mime + ";base64," + d.logo_base64)
        : (d.logo_url || null);
      pendingLogoMime = null;
      pendingLogoBase64 = null;
      clearLogoRequested = false;
      $("logo-status").textContent = dataUrl ? tr("لوگو فعال است", "Logo active") : tr("بدون لوگو", "No custom logo");
      applyBrandingUi(d.brand_name, dataUrl);
    } catch (e) {
      showToast(String(e.message || e));
    }
  }

  async function loadBusinessesAndDashboard() {
    const list = await apiJson("/api/v2/businesses");
    const sel = $("biz-select");
    sel.textContent = "";
    (list || []).forEach((b) => {
      const opt = document.createElement("option");
      opt.value = b.id;
      opt.textContent = b.name;
      sel.appendChild(opt);
    });
    activeBusinessId = list && list[0] ? list[0].id : "";
    if (activeBusinessId) {
      sel.value = activeBusinessId;
      await refreshDashboard();
      await loadSyncClients();
    }
    await loadBranding();
  }

  async function loadSyncClients() {
    const box = $("sync-clients-list");
    if (!accessToken || !activeBusinessId) {
      box.textContent = tr("برای مشاهدهٔ آخرین زمان سینک دستگاه‌ها وارد شوید.", "Sign in to view connected sync clients.");
      return;
    }
    try {
      const clients = await apiJson("/api/v2/sync/clients");
      box.textContent = "";
      if (!clients || clients.length === 0) {
        box.textContent = tr("هنوز هیچ دستگاهی همگام‌سازی نشده است.", "No client device has synced yet.");
        return;
      }
      clients.forEach((c) => {
        const row = document.createElement("div");
        row.style.borderTop = "1px solid var(--border)";
        row.style.padding = "8px 0";
        const title = document.createElement("div");
        title.style.color = "var(--text)";
        title.style.fontWeight = "600";
        const shortId = String(c.device_id || "").slice(0, 8);
        title.textContent = (c.client_name || shortId) + " • " + (c.platform || "unknown");
        const meta = document.createElement("div");
        const synced = c.last_sync_at ? new Date(c.last_sync_at).toLocaleString() : "—";
        meta.textContent = tr("آخرین سینک: ", "Last sync: ") + synced + " | " + tr("عقب‌ماندگی: ", "Lag: ") + String(c.lag_events ?? 0);
        row.appendChild(title);
        row.appendChild(meta);
        box.appendChild(row);
      });
    } catch (e) {
      box.textContent = String(e.message || e);
    }
  }

  async function refreshDashboard() {
    if (!accessToken || !activeBusinessId) return;
    try {
      const k = await apiJson("/api/v2/businesses/dashboard");
      $("k-persons").textContent = String(k.persons_count ?? "0");
      $("k-products").textContent = String(k.products_count ?? "0");
      $("k-docs").textContent = String(k.documents_count ?? "0");
    } catch (_) {}
  }

  async function doAuth(endpoint) {
    const email = $("email-input").value.trim();
    const password = $("password-input").value;
    if (!email || !password) return showToast(tr("ایمیل و رمز عبور الزامی است.", "Email and password required."));
    try {
      const deviceId = (crypto.randomUUID ? crypto.randomUUID() : "00000000-0000-7000-8000-000000000001");
      const payload = endpoint.endsWith("/login")
        ? { identifier: email, password, device_id: deviceId }
        : { email, password, device_id: deviceId };
      const pair = await apiJson(endpoint, {
        method: "POST",
        body: JSON.stringify(payload),
      });
      accessToken = pair.access_token;
      $("password-input").value = "";
      $("auth-form-area").classList.add("hidden");
      $("session-area").classList.remove("hidden");
      $("session-user").textContent = tr("وارد شده با: ", "Signed in as: ") + (pair.user?.email || pair.user?.mobile || email);
      await loadBusinessesAndDashboard();
      showToast(tr("ورود با موفقیت انجام شد.", "Signed in."));
    } catch (e) {
      showToast(String(e.message || e));
    }
  }

  async function restoreWebSession() {
    try {
      const pair = await apiJson("/api/v2/auth/refresh", { method: "POST", body: "{}" });
      if (pair && pair.access_token) {
        accessToken = pair.access_token;
        $("auth-form-area").classList.add("hidden");
        $("session-area").classList.remove("hidden");
        const label = pair.user?.email || pair.user?.mobile || "";
        $("session-user").textContent = tr("وارد شده با: ", "Signed in as: ") + label;
        await loadBusinessesAndDashboard();
      }
    } catch (_) {
      // No active session cookie yet.
    }
  }

  $("server-url-badge").textContent = window.location.origin;
  $("copy-url-btn").addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(window.location.origin);
      showToast(tr("آدرس سرور کپی شد.", "Server URL copied."));
    } catch (_) {
      showToast(window.location.origin);
    }
  });
  $("lang-btn").addEventListener("click", () => { lang = lang === "fa" ? "en" : "fa"; applyLang(); });
  $("login-btn").addEventListener("click", () => doAuth("/api/v2/auth/login"));
  $("register-btn").addEventListener("click", () => doAuth("/api/v2/auth/register"));
  $("logout-btn").addEventListener("click", async () => {
    try {
      if (accessToken) {
        await apiJson("/api/v2/auth/logout", { method: "POST" });
      }
    } catch (_) {}
    accessToken = "";
    activeBusinessId = "";
    $("auth-form-area").classList.remove("hidden");
    $("session-area").classList.add("hidden");
    $("k-persons").textContent = "—";
    $("k-products").textContent = "—";
    $("k-docs").textContent = "—";
    loadSyncClients();
    loadBranding();
  });
  $("refresh-clients-btn").addEventListener("click", () => loadSyncClients());
  $("biz-select").addEventListener("change", (ev) => {
    activeBusinessId = ev.target.value;
    refreshDashboard();
    loadSyncClients();
    loadBranding();
  });
  $("brand-scope").addEventListener("change", () => loadBranding());
  $("brand-logo-file").addEventListener("change", (ev) => {
    const file = ev.target.files && ev.target.files[0];
    if (!file) return;
    if (!["image/png", "image/jpeg", "image/webp"].includes(file.type)) {
      ev.target.value = "";
      return showToast(tr("فقط PNG / JPEG / WebP مجاز است (SVG مجاز نیست).", "Only PNG / JPEG / WebP allowed."));
    }
    if (file.size > 262144) {
      ev.target.value = "";
      return showToast(tr("حجم لوگو نباید بیشتر از ۲۵۶ کیلوبایت باشد.", "Logo must be <= 256 KiB."));
    }
    const reader = new FileReader();
    reader.onload = () => {
      const result = String(reader.result || "");
      const idx = result.indexOf(",");
      if (idx > 0) {
        pendingLogoMime = file.type;
        pendingLogoBase64 = result.slice(idx + 1);
        clearLogoRequested = false;
        $("logo-status").textContent = file.name;
        applyBrandingUi($("brand-name-input").value, result);
      }
    };
    reader.readAsDataURL(file);
  });
  $("clear-logo-btn").addEventListener("click", () => {
    pendingLogoMime = null;
    pendingLogoBase64 = null;
    clearLogoRequested = true;
    $("brand-logo-file").value = "";
    $("logo-status").textContent = tr("لوگو پس از ذخیره حذف می‌شود.", "Logo will be removed on save.");
    applyBrandingUi($("brand-name-input").value, null);
  });
  $("save-brand-btn").addEventListener("click", async () => {
    if (!accessToken || !activeBusinessId) {
      return showToast(tr("برای ذخیره برند ابتدا وارد شوید.", "Sign in first to save branding."));
    }
    const scope = $("brand-scope").value;
    const path = scope === "business" ? "/api/v2/businesses/branding" : "/api/v2/branding";
    try {
      const body = {
        brand_name: $("brand-name-input").value.trim(),
        logo_mime: pendingLogoMime,
        logo_base64: pendingLogoBase64,
        clear_logo: clearLogoRequested,
      };
      const saved = await apiJson(path, { method: "PUT", body: JSON.stringify(body) });
      const dataUrl = (saved.logo_mime && saved.logo_base64)
        ? ("data:" + saved.logo_mime + ";base64," + saved.logo_base64)
        : null;
      pendingLogoMime = null;
      pendingLogoBase64 = null;
      clearLogoRequested = false;
      $("brand-logo-file").value = "";
      $("logo-status").textContent = dataUrl ? tr("ذخیره شد.", "Saved.") : tr("بدون لوگو", "No custom logo");
      applyBrandingUi(saved.brand_name, dataUrl);
      showToast(tr("تنظیمات برند با موفقیت ذخیره شد.", "Branding saved successfully."));
    } catch (e) {
      showToast(String(e.message || e));
    }
  });
  document.querySelectorAll(".export-btn").forEach((btn) => {
    btn.addEventListener("click", async () => {
      if (!accessToken || !activeBusinessId) return showToast(tr("ابتدا وارد شوید.", "Sign in first."));
      try {
        const path = btn.getAttribute("data-path");
        const res = await fetch(path, {
          headers: { Authorization: "Bearer " + accessToken, "X-Business-Id": activeBusinessId },
        });
        if (!res.ok) throw new Error("HTTP " + res.status);
        const blob = await res.blob();
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a");
        a.href = url;
        a.download = path.split("?")[0].split("/").slice(-2, -1)[0] + "." + (path.split("format=")[1] || "bin");
        a.click();
        URL.revokeObjectURL(url);
      } catch (e) {
        showToast(String(e.message || e));
      }
    });
  });

  async function loadProjects() {
    if (!accessToken || !activeBusinessId) return showToast(tr("ابتدا وارد شوید.", "Sign in first."));
    const box = $("projects-list");
    box.replaceChildren();
    try {
      const items = await apiJson("/api/v2/projects");
      if (!Array.isArray(items) || items.length === 0) {
        box.textContent = tr("پروژه‌ای ثبت نشده است.", "No projects yet.");
        return;
      }
      items.slice(0, 10).forEach((p) => {
        const line = document.createElement("div");
        line.textContent = (p.code || "") + " — " + (p.name || "");
        box.appendChild(line);
      });
    } catch (e) {
      box.textContent = String(e.message || e);
    }
  }
  async function loadPlugins() {
    if (!accessToken || !activeBusinessId) return showToast(tr("ابتدا وارد شوید.", "Sign in first."));
    const box = $("plugins-list");
    box.replaceChildren();
    try {
      const items = await apiJson("/api/v2/businesses/plugins");
      items.forEach((p) => {
        const row = document.createElement("div");
        row.className = "row";
        row.style.marginTop = "4px";
        const lbl = document.createElement("span");
        lbl.textContent = p.name + " [" + (p.is_enabled ? tr("فعال", "ON") : tr("غیرفعال", "OFF")) + "]";
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "ghost";
        btn.textContent = p.is_enabled ? tr("غیرفعال‌سازی", "Disable") : tr("فعال‌سازی", "Enable");
        btn.addEventListener("click", async () => {
          try {
            const action = p.is_enabled ? "disable" : "enable";
            await apiJson("/api/v2/businesses/plugins/" + encodeURIComponent(p.id) + "/" + action, { method: "POST" });
            loadPlugins();
          } catch (e) {
            showToast(String(e.message || e));
          }
        });
        row.appendChild(lbl);
        row.appendChild(btn);
        box.appendChild(row);
      });
    } catch (e) {
      box.textContent = String(e.message || e);
    }
  }
  $("create-proj-btn").addEventListener("click", async () => {
    if (!accessToken || !activeBusinessId) return showToast(tr("ابتدا وارد شوید.", "Sign in first."));
    const code = $("proj-code-input").value.trim();
    const name = $("proj-name-input").value.trim();
    if (!code || !name) return showToast(tr("کد و نام پروژه الزامی است.", "Code and name are required."));
    try {
      await apiJson("/api/v2/projects", { method: "POST", body: JSON.stringify({ code, name }) });
      $("proj-code-input").value = "";
      $("proj-name-input").value = "";
      showToast(tr("پروژه ثبت شد.", "Project created."));
      loadProjects();
    } catch (e) {
      showToast(String(e.message || e));
    }
  });
  $("refresh-projects-btn").addEventListener("click", loadProjects);
  $("refresh-plugins-btn").addEventListener("click", loadPlugins);
  $("run-backup-btn").addEventListener("click", async () => {
    if (!accessToken || !activeBusinessId) return showToast(tr("ابتدا وارد شوید.", "Sign in first."));
    try {
      const b = await apiJson("/api/v2/backups/run", { method: "POST" });
      $("wave-status").textContent = tr("بکاپ انجام شد: ", "Backup completed: ") + String(b.size_bytes || 0) + " B • SHA-256 " + String(b.sha256_hex || "").slice(0, 12);
    } catch (e) {
      $("wave-status").textContent = String(e.message || e);
    }
  });
  $("refresh-notifs-btn").addEventListener("click", async () => {
    if (!accessToken || !activeBusinessId) return showToast(tr("ابتدا وارد شوید.", "Sign in first."));
    const box = $("wave-status");
    box.replaceChildren();
    try {
      const items = await apiJson("/api/v2/notifications");
      box.textContent = tr("تعداد اعلانات: ", "Notifications: ") + String(Array.isArray(items) ? items.length : 0);
    } catch (e) {
      box.textContent = String(e.message || e);
    }
  });
  $("refresh-admin-mon-btn").addEventListener("click", async () => {
    if (!accessToken) return showToast(tr("ابتدا وارد شوید.", "Sign in first."));
    const box = $("admin-mon-output");
    try {
      const m = await apiJson("/api/v2/admin/monitoring");
      const host = m.host || {};
      const cnt = m.counts || {};
      box.textContent = "RAM: " + String(host.mem_available_kb || 0) + "/" + String(host.mem_total_kb || 0)
        + " KiB • Swap: " + String(host.swap_used_percent || 0)
        + "% • " + tr("کسب‌وکارها: ", "Businesses: ") + String(cnt.businesses || 0)
        + " • " + tr("کاربران: ", "Users: ") + String(cnt.users || 0)
        + " • " + tr("افزونه‌ها: ", "Plugins: ") + String(m.plugins_registered || 0);
    } catch (e) {
      box.textContent = tr("دسترسی محدود به سوپرادمین یا خطا: ", "Superadmin only or error: ") + String(e.message || e);
    }
  });

  applyLang();
  loadBranding();
  restoreWebSession();
})();
"#;

/// Static JavaScript bundle for the self-hosted web portal (`GET /assets/web-portal.js`).
pub(crate) async fn web_portal_js_handler() -> Response {
    let mut resp = (StatusCode::OK, WEB_PORTAL_JS).into_response();
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/javascript; charset=utf-8"),
    );
    resp
}
