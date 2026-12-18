//! Exhaustive Jalali (Solar Hijri) round-trip and leap-year boundary tests across 1300–1500 SH.

use chrono::NaiveDate;
use hesabix_core::calendar::{
    CalendarType, JalaliDate, format_date_for_calendar, is_jalali_leap_year, jalali_month_days,
};
use hesabix_core::error::DomainError;

#[test]
fn jalali_roundtrip_1300_to_1500_sh() -> Result<(), DomainError> {
    let mut checked = 0u64;
    for jy in 1300..=1500 {
        for jm in 1..=12 {
            let days = jalali_month_days(jy, jm)?;
            for jd in 1..=days {
                let j = JalaliDate::new(jy, jm, jd)?;
                let g = j.to_gregorian()?;
                let back = JalaliDate::from_gregorian(g)?;
                assert_eq!(back, j, "round-trip mismatch for {j} -> {g} -> {back}");
                checked += 1;
            }
        }
    }
    assert!(
        checked > 73_000,
        "expected > 73k days checked, got {checked}"
    );
    Ok(())
}

#[test]
fn known_official_iranian_dates_and_leap_years() -> Result<(), DomainError> {
    let cases = [
        (1395, 1, 1, 2016, 3, 20),
        (1395, 12, 30, 2017, 3, 20), // leap
        (1399, 12, 30, 2021, 3, 20), // leap
        (1403, 1, 1, 2024, 3, 20),
        (1403, 12, 30, 2025, 3, 20), // leap
        (1404, 1, 1, 2025, 3, 21),
        (1404, 12, 29, 2026, 3, 20), // non-leap
        (1405, 1, 1, 2026, 3, 21),
        (1405, 9, 27, 2026, 12, 18),
        (1408, 12, 30, 2030, 3, 20), // leap
    ];
    for (jy, jm, jd, gy, gm, gd) in cases {
        let j = JalaliDate::new(jy, jm, jd)?;
        let g = NaiveDate::from_ymd_opt(gy, gm, gd).ok_or(DomainError::InvalidGregorianDate {
            year: gy,
            month: gm,
            day: gd,
        })?;
        assert_eq!(j.to_gregorian()?, g, "J->G failed for {j}");
        assert_eq!(JalaliDate::from_gregorian(g)?, j, "G->J failed for {g}");
    }

    assert!(is_jalali_leap_year(1395)?);
    assert!(is_jalali_leap_year(1399)?);
    assert!(is_jalali_leap_year(1403)?);
    assert!(!is_jalali_leap_year(1404)?);
    assert!(is_jalali_leap_year(1408)?);

    // Esfand 30 clamping when advancing from leap year 1403 to common year 1404.
    let leap_end = JalaliDate::new(1403, 12, 30)?;
    let clamped = leap_end.add_years_clamped(1)?;
    assert_eq!(clamped, JalaliDate::new(1404, 12, 29)?);
    assert!(JalaliDate::new(1404, 12, 30).is_err());

    let today = NaiveDate::from_ymd_opt(2026, 12, 18)
        .ok_or(DomainError::Validation("invalid date".to_owned()))?;
    assert_eq!(
        format_date_for_calendar(today, CalendarType::Jalali)?,
        "1405/09/27"
    );
    assert_eq!(
        format_date_for_calendar(today, CalendarType::Gregorian)?,
        "2026-12-18"
    );
    Ok(())
}
