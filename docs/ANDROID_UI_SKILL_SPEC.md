# Android UI/UX Design & Optimization Spec (`Hesabix v2`)

Synthesized from the three requested design & optimization skills:
1. **`ui-ux-pro-max-skill`** (`nextlevelbuilder/ui-ux-pro-max-skill`: `jetpack-compose.csv` + `pro-rules.md` + fintech reasoning)
2. **`ui-research`** (`aiforui.dev/skills/ui-research`: comparing best-in-class fintech/accounting mobile apps)
3. **`SkillOpt`** (`microsoft/SkillOpt`: iterative, held-out gated checklist — only ship upgrades passing strict verification criteria)

## 1. Visual Direction & Color Tokens (`ui-ux-pro-max` Fintech Profile)

- **Style**: Neo-Fintech Clarity (layered tonal elevation, generous whitespace, high-contrast tabular numbers, zero generic wireframe borders).
- **Dark Mode (OLED-friendly default option)**:
  - Canvas background: `#0B1120` (Midnight Slate)
  - Elevated card surface: `#111827` / `#182234` / `#1F2D42`
  - Brand Primary: `#14B8A6` (Teal Emerald) with `#2DD4BF` highlights
  - Semantic tokens (`LocalHesabixColors`):
    - Inflow / Profit / Cleared: `#10B981` (soft surface `#0F2E26`)
    - Outflow / Expense / Bounced / Overdue: `#F43F5E` (soft surface `#35141E`)
    - Warning / Due Soon / Offline Pending: `#F59E0B` (soft surface `#33250C`)
    - Info / Transfer / Synced: `#38BDF8` (soft surface `#0E273B`)
- **Light Mode (Warm Pearl)**:
  - Canvas background: `#F6F8FB`
  - Card surface: `#FFFFFF` / `#EEF2F7`
  - Brand Primary: `#0F766E`
  - Text primary `#0F172A`, secondary `#475569` (all contrast ratios >= `4.5:1`).
- **Typography**: Bundled `GheychiFa` (`Plus Jakarta Sans` Latin/digits + `Vazirmatn` Persian, SIL OFL 1.1) with `fontFeatureSettings = "tnum"` on every numeric/monetary readout so columns never jitter.

## 2. Reference Patterns (`ui-research`)

Compared across 5 reference patterns (accounting + fintech + POS + open-source):
1. **BluBank / Revolut Mobile** (Neo-bank hero & card hierarchy): Single high-trust hero liquidity card with gradient backdrop, live Toman/Rial switch pill, instant inflow/outflow split, and clean 8-tile quick action grid.
2. **Zoho Books / Wave Mobile** (SMB accounting): Tabular KPIs, due-invoice/check alert strips directly below hero, drill-down P&L & AR/AP cards.
3. **Square / Loyverse Mobile POS** (Touch checkout): Searchable product chips, bottom sticky checkout bar showing exact total + item count, single-tap cash/card/bank/credit settlement, instant shareable receipt sheet.
4. **Sayad / Iranian Accounting Tools (`سپیدار`, `حسابفا`, `پارمیس`)**: Native Jalali date picker sheet with quick offsets (`امروز`, `دیروز`, `+۷`, `+۳۰`, `+۶۰`), Sayad 16-digit check tracker, and **offline Iranian Bank SMS Assistant** parsing Rial/Toman notifications directly into vouchers.
5. **Material 3 Expressive (`Now in Android`)**: Edge-to-edge layout, `NavigationBar` with exactly 5 concise tabs (`خانه`, `فروش`, `خزانه`, `اشخاص و کالا`, `بیشتر`), `ModalBottomSheet` forms, `AnimatedContent` tab transitions, and `FragmentActivity` + `BiometricPrompt`.

## 3. Jetpack Compose & Pro Rules Checklist (`SkillOpt` Gated)

- [x] **No emoji as structural UI icons**: 100% Material vector icons (`Icons.Rounded.*` / `Icons.Filled.*`).
- [x] **Touch targets >= 48dp**: All navigation, POS quantity steppers, quick actions, and PIN keypad buttons sized >= `48.dp`.
- [x] **BiDi / RTL correctness**: Root `LocalLayoutDirection` respects `fa -> RTL` / `en -> LTR`; numeric amounts, codes (`OFF-...`), Sayad IDs, card tails, and phone numbers render cleanly in `LTR` islands.
- [x] **Zero `Double`/`Float` money math**: All math in Rust `rust_decimal`; Kotlin display conversion uses `java.math.BigDecimal`.
- [x] **Immutable snapshot state & stable list keys**: All `LazyColumn` items use `key = { it.id }`; all DTOs are immutable Kotlin `data class`es.
- [x] **Zero secrets in `SharedPreferences`**: Only non-secret UI prefs (`isPersian`, `darkTheme`, `isToman`, `lastSlot`); Argon2id PIN hash lives strictly inside encrypted SQLCipher `app_settings`.
- [x] **Empty states & inline error feedback**: Every empty list shows an actionable vector icon + primary button CTA (never a blank screen).
- [x] **JNI Contract Gate**: Automated static verification asserts every `external fun native*` in `HesabixNativeBridge.kt` matches a `#[unsafe(no_mangle)] pub extern "system" fn Java_ir_hesabix_app_bridge_HesabixNativeBridge_native*` in `hesabix-android-ffi`.
