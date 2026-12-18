# Research: Jalali (Shamsi) Calendar, Exact Fixed-Point Math & Numeral Normalization

## Decision Context

Hesabix serves Iranian and international accounting businesses (`ADR-005`, `ADR-010`). Precision mismatches in fixed-point rounding or off-by-one Jalali leap-year conversions break tax reports, fiscal period checks, and document numbering.

## Upstream Precision Specification (`hesabix/arc`)

From direct inspection of `hesabixAPI/adapters/db/models/`:
- `document_line.py`:
  - `debit`, `credit`: `Numeric(18, 2)`
  - `quantity`: `Numeric(18, 6)`
  - `exchange_rate`: `Numeric(24, 10)` (`1 unit of doc currency = exchange_rate * base currency`)
  - `debit_base`, `credit_base`: `Numeric(24, 6)`
- `invoice_item_line.py`:
  - `quantity`: `Numeric(18, 6)`
  - `ledger_unit_cogs`: `Numeric(18, 6)`
  - `ledger_line_cogs`: `Numeric(18, 2)`
  - `ledger_line_gross_profit`: `Numeric(18, 2)`
  - `purchase_price_snapshot_unit_cost_base`: `Numeric(18, 6)`
  - `purchase_price_snapshot_factor`: `Numeric(18, 6)`
- `currency.py`:
  - `decimal_places`: `SmallInteger` (`0` for IRR/Toman, `2` for USD/EUR)
  - `round_monetary_amounts`: `Boolean`

## Rust Fixed-Point Strategy (`rust_decimal::Decimal`)

- `rust_decimal::Decimal` (128-bit struct: 96-bit integer mantissa = **28–29 significant decimal digits**, base-10 scale `0..=28`).
- Fits `NUMERIC(18,2)`, `NUMERIC(18,6)`, and `NUMERIC(24,6)` cleanly with room for intermediate sums.
- **Overflow guard for `NUMERIC(24,10)`**: Multiplying a large Iranian Rial invoice amount (e.g., `10^14` IRR) by a high-precision 10-decimal `exchange_rate` can temporarily exceed 28–29 significant digits if done naively! Always normalize trailing zeros before multiplying, use `checked_mul` / `checked_add`, and return `DomainError::ArithmeticOverflow` rather than panicking or saturating. Evaluate `bigdecimal` strictly for extreme intermediate FX products if parity tests trigger overflow.
- **Wire & SQLite format**: Serialize `Decimal` as normalized base-10 strings (`"1250000.50"`, never JSON numbers or SQLite `REAL`).
- **Rounding**: Check upstream Python `Decimal` rounding mode across invoice tax/discount calculators before locking `RoundingStrategy::MidpointNearestEven` vs `MidpointAwayFromZero` in Plan 002 (flagged as Open Question #3 in [../MAP.md](../MAP.md)).

## Jalali (Shamsi) Calendar Crate Evaluation

| Crate | Pros | Cons / Risks |
|---|---|---|
| **`icu_calendar`** (ICU4X `Persian`) | Official Unicode Consortium / ICU4X backing, `no_std`-friendly, multi-calendar | Heavier data-provider setup; verify astronomical vs algorithmic leap-year equivalence with Python `jdatetime` |
| **`jalali-calendar`** | Standalone, `JalaliDate`/`JalaliDateTime`, month-end clamping, `strftime` formatting, Persian/Arabic digit helpers | Smaller maintainer base; verify leap-year test table |
| **`parsidate`** | Built directly on `chrono` (`NaiveDate`), `serde` support | Verify leap-year equivalence for 1399/1403/1404/1408 SH |

**Selection rule for Plan 002**: Benchmark/test candidate crate against a generated golden fixture table covering **every single day from 1300-01-01 SH through 1500-12-29/30 SH** exported from upstream Python `jdatetime` (especially leap years `1395`, `1399`, `1403`, `1404`, `1408`, and `Esfand 30` boundaries). Reject any crate with even a single day mismatch!

## Numeral & Persian Text Normalization

Normalize user input at parsing/search boundaries (never mutating legal names unnecessarily on display):
- Persian digits `۰۱۲۳۴۵۶۷۸۹` (`U+06F0..=U+06F9`) -> ASCII `0123456789`
- Arabic-Indic digits `٠١٢٣٤٥٦٧٨٩` (`U+0660..=U+0669`) -> ASCII `0123456789`
- Arabic Yeh `ي` (`U+064A`) -> Persian Yeh `ی` (`U+06CC`)
- Arabic Kaf `ك` (`U+0643`) -> Persian Kaf `ک` (`U+06A9`)
- Preserve Persian ZWNJ `U+200C` (`نیم‌فاصله`) in display text; provide a folded search key column for FTS5 so searching both with and without half-space matches.

## Primary Sources

- `rust_decimal` on crates.io / docs.rs: `https://crates.io/crates/rust_decimal` (`1.43.x`, `serde` / `db-postgres` features).
- `icu_calendar`: `https://docs.rs/icu_calendar/`.
- `jalali-calendar`: `https://docs.rs/jalali_calendar/`.
- `parsidate`: `https://docs.rs/parsidate/`.
- Upstream `hesabix/arc`: `hesabixAPI/app/core/calendar.py`, `hesabixAPI/adapters/db/models/document_line.py`, `invoice_item_line.py`, `currency.py`, `docs/DOCUMENT_NUMBERING_SETTINGS_SCENARIO.md`.

## Semantic Traps & Pitfalls

1. **Persian leap year algorithm divergence (33-year vs astronomical)**: `1403` SH and `1404` SH boundary cases differ between naive 33-year approximations and astronomical/Birashk tables (matching Python `jdatetime`). Mandatory 200-year daily golden-table test catches this immediately.
2. **Storing Jalali strings in SQL `DATE`**: Breaks range queries, cross-calendar sorting, and `BETWEEN fiscal_year.start_date AND end_date`. Always store ISO Gregorian `DATE` and convert at edges.
3. **IRR vs Toman decimal-place display**: `Currency.decimal_places == 0` rounds display amounts, yet `DocumentLine` allows `NUMERIC(18,2)`. Document-level rounding adjustments (`rounding_diff` line or final-line penny allocation) must ensure `SUM(debit_base) == SUM(credit_base)` exactly after FX conversion.
4. **Silent `parse()` failure on Persian digits**: Calling `str::parse::<Decimal>()` on `"۱۲۵۰۰"` fails unless normalized first. Always pass numeric form inputs through `normalize_digits()`.
5. **`Esfand 30` date clamping**: Adding 1 year to `1403/12/30` (leap year) yields `1404/12/29` (non-leap), never panic or roll silently into `1405/01/01`.
