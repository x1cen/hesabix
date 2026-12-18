# مقایسه معماری: نسخه اصلی (`hesabix/arc`) در برابر نسخه بازنویسی‌شده (Hesabix v2)

این سند تفاوت‌های معماری، عملکرد، آفلاین، امنیت و نگهداری بین نسخه اصلی [`hesabix/arc`](https://source.hesabix.ir/hesabix/arc) و معماری جدید **Hesabix v2** را به‌صورت ساختاریافته مقایسه می‌کند.

| معیار | نسخه اصلی (`hesabix/arc`) | نسخه بازنویسی‌شده (Hesabix v2) |
| :--- | :--- | :--- |
| **بک‌اند (سرور)** | Python / FastAPI (تفسیرشده، محدودیت GIL) | **Rust 1.100 / Axum 0.8** (کامپایل‌شده با ThinLTO، بدون GIL، باینری ~7.5 MB) |
| **دیتابیس سرور** | PostgreSQL / SQLAlchemy (جداسازی مستأجر در سطح اپلیکیشن) | **PostgreSQL 16 + `sqlx-core`/`sqlx-postgres`** با `FORCE ROW LEVEL SECURITY` و نقش `NOBYPASSRLS` |
| **UI اندروید** | Dart / Flutter (موتور رندر جداگانه Impeller/Skia) | **Kotlin + Jetpack Compose Material 3** بومی + پل JNI ایمن (`hesabix-android-ffi`) روی هسته Rust |
| **UI دسکتاپ (مک، ویندوز و لینوکس)** | Dart / Flutter (وابسته به موتور گرافیکی Flutter) | **GPUI 0.3 (`gpui-kit 1.0`, `https://gpui.rs/`)** با رندر مستقیم GPU تا **120 FPS** (Metal روی macOS Apple Silicon و Intel با Keychain و `.dmg`، Direct3D 11 روی ویندوز، Wayland/X11 روی لینوکس، بدون WebView) |
| **پشتیبانی لینوکس** | غیرفعال یا محدود | **بومی کامل** (بسته‌های `.deb` و `.tar.gz` بدون وابستگی به WebKit2GTK) |
| **حالت آفلاین واقعی** | وابسته به اینترنت / بدون صف همگام‌سازی تراکنشی حسابداری | **آفلاین کامل** روی اندروید، مک، ویندوز و لینوکس با **SQLCipher AES-256** (SQLite 3.54.1) و جستجوی سریع FTS5 سازگار با نیم‌فاصله |
| **همگام‌سازی خودکار** | فاقد پروتکل بازیابی خودکار حسابداری‌محور | **Hybrid Sync (Push-first-then-Pull)**: UUIDv7، ساعت HLC، صف Outbox با Idempotency، کد موقت تغییرناپذیر `OFF-<device>-<seq>` با نگاشت خودکار به کد رسمی و Conflict Review Queue |
| **دقت محاسبات مالی** | در معرض ریسک Float در برخی لایه‌های کلاینت | **۱۰۰٪ `rust_decimal` دقیق** (بدون حتی یک `f32`/`f64` یا `REAL` در کل workspace و دیتابیس محلی) |
| **امنیت رمزنگاری و احراز هویت** | پشتیبانی از الگوریتم‌های قدیمی (`bcrypt` و موارد مشابه) | **Argon2id خالص** + **Ed25519** (صفر `bcrypt`) + رمزنگاری کامل دیتابیس محلی + قفل PIN محلی + جلوگیری از Backup/Extraction در اندروید (`allowBackup="false"`, `dataExtractionRules`) |
| **ایمنی حافظه و کیفیت کد** | ریسک خطاهای زمان اجرا (Exception / Null / Type) | `#![forbid(unsafe_code)]` روی تمام crateهای اصلی (جز پوسته نازک JNI با `catch_unwind`)، ممنوعیت `unwrap`/`expect`/`panic` در clippy |
| **مدیریت وابستگی‌ها و CI/CD** | فاقد گیت سخت‌گیرانه آسیب‌پذیری و SBOM | **GitHub Actions** (اجرای دستی با `workflow_dispatch`) با SHA pinning ۴۰ کاراکتری، `cargo-deny`، `cargo-audit` (۰ آسیب‌پذیری)، `CycloneDX SBOM`، `Build Provenance Attestation` و بررسی تراز ۱۶ کیلوبایتی صفحات اندروید |
| **سرعت بیلد و CI** | بازسازی کامل وابستگی‌ها در هر اجرا | لینکر `lld`، `codegen-units=16` + ThinLTO موازی، کش BuildKit/GHA Docker، `Swatinem/rust-cache`، کش Perl/NASM و NDK/Gradle + اجرای دستی بدون بیلدهای خودکار ناخواسته |
| **مهاجرت از نسخه قبلی** | مدل داده قدیمی | **Greenfield مستقل** (`ADR-015`): طراحی آزاد از صفر برای حداکثر سرعت و امنیت بدون بار سازگاری قدیمی |
