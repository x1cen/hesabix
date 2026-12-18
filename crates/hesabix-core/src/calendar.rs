//! Exact Gregorian <-> Jalali (Solar Hijri / Shamsi) calendar conversion.
//!
//! All database storage remains ISO-8601 Gregorian `NaiveDate`; conversion happens
//! exclusively at API, document-numbering, and UI boundaries (`R-04`, `ADR-010`).

use crate::error::DomainError;
use chrono::{Datelike, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Calendar display/numbering preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum CalendarType {
    /// Gregorian calendar (ISO-8601).
    Gregorian,
    /// Jalali (Persian / Solar Hijri) calendar.
    #[default]
    Jalali,
}

/// Persian (Jalali) calendar date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct JalaliDate {
    /// Solar Hijri year (e.g., 1405).
    pub year: i32,
    /// Month in `1..=12` (Farvardin = 1, Esfand = 12).
    pub month: u32,
    /// Day in `1..=31`.
    pub day: u32,
}

/// Iranian official Solar Hijri leap-year breakpoint table (Borkowski / `jalaali` algorithm).
const JALALI_BREAKS: [i32; 20] = [
    -61, 9, 38, 199, 426, 686, 756, 818, 1111, 1181, 1210, 1635, 2060, 2097, 2192, 2262, 2324,
    2394, 2456, 3178,
];

/// Persian month names (Farvardin .. Esfand).
pub const JALALI_MONTH_NAMES_FA: [&str; 12] = [
    "فروردین",
    "اردیبهشت",
    "خرداد",
    "تیر",
    "مرداد",
    "شهریور",
    "مهر",
    "آبان",
    "آذر",
    "دی",
    "بهمن",
    "اسفند",
];

/// Persian weekday names ordered Monday..Sunday to match `chrono::Weekday::num_days_from_monday`.
pub const JALALI_WEEKDAY_NAMES_FA: [&str; 7] = [
    "دوشنبه",
    "سه‌شنبه",
    "چهارشنبه",
    "پنج‌شنبه",
    "جمعه",
    "شنبه",
    "یکشنبه",
];

struct JalCal {
    leap: i32,
    gy: i32,
    march: i32,
}

fn jal_cal(jy: i32) -> Result<JalCal, DomainError> {
    if !(JALALI_BREAKS[0]..JALALI_BREAKS[19]).contains(&jy) {
        return Err(DomainError::InvalidJalaliDate {
            year: jy,
            month: 1,
            day: 1,
        });
    }
    let gy = jy + 621;
    let mut leap_j = -14;
    let mut jp = JALALI_BREAKS[0];
    let mut jump = 0;

    for &jm in &JALALI_BREAKS[1..] {
        jump = jm - jp;
        if jy < jm {
            break;
        }
        leap_j += (jump / 33) * 8 + ((jump % 33) / 4);
        jp = jm;
    }

    let mut n = jy - jp;
    leap_j += (n / 33) * 8 + (((n % 33) + 3) / 4);
    if (jump % 33) == 4 && (jump - n) == 4 {
        leap_j += 1;
    }

    let leap_g = (gy / 4) - (((gy / 100) + 1) * 3 / 4) - 150;
    let march = 20 + leap_j - leap_g;

    if jump - n < 6 {
        n = n - jump + ((jump + 4) / 33) * 33;
    }
    let mut leap = (((n + 1) % 33) - 1) % 4;
    if leap == -1 {
        leap = 4;
    }
    Ok(JalCal { leap, gy, march })
}

fn g2d(gy: i32, gm: i32, gd: i32) -> i32 {
    let mut d = ((gy + (gm - 8) / 6 + 100_100) * 1461) / 4 + (153 * ((gm + 9) % 12) + 2) / 5 + gd
        - 34_840_408;
    d = d - (((gy + 100_100 + (gm - 8) / 6) / 100) * 3) / 4 + 752;
    d
}

fn d2g(jdn: i32) -> Result<NaiveDate, DomainError> {
    let mut j = 4 * jdn + 139_361_631;
    j = j + (((4 * jdn + 183_187_720) / 146_097) * 3) / 4 * 4 - 3_908;
    let i = ((j % 1461) / 4) * 5 + 308;
    let gd = ((i % 153) / 5) + 1;
    let gm = ((i / 153) % 12) + 1;
    let gy = j / 1461 - 100_100 + (8 - gm) / 6;
    let month = u32::try_from(gm).map_err(|_| DomainError::InvalidGregorianDate {
        year: gy,
        month: 0,
        day: 0,
    })?;
    let day = u32::try_from(gd).map_err(|_| DomainError::InvalidGregorianDate {
        year: gy,
        month,
        day: 0,
    })?;
    NaiveDate::from_ymd_opt(gy, month, day).ok_or(DomainError::InvalidGregorianDate {
        year: gy,
        month,
        day,
    })
}

fn j2d(jy: i32, jm: i32, jd: i32) -> Result<i32, DomainError> {
    let r = jal_cal(jy)?;
    Ok(g2d(r.gy, 3, r.march) + (jm - 1) * 31 - (jm / 7) * (jm - 7) + jd - 1)
}

fn d2j(jdn: i32) -> Result<JalaliDate, DomainError> {
    let g = d2g(jdn)?;
    let gy = g.year();
    let mut jy = gy - 621;
    let r = jal_cal(jy)?;
    let jdn1f = g2d(gy, 3, r.march);
    let mut k = jdn - jdn1f;

    let (jm, jd) = if k >= 0 {
        if k <= 185 {
            (1 + k / 31, (k % 31) + 1)
        } else {
            k -= 186;
            (7 + k / 30, (k % 30) + 1)
        }
    } else {
        jy -= 1;
        k += 179;
        if r.leap == 1 {
            k += 1;
        }
        (7 + k / 30, (k % 30) + 1)
    };

    let month = u32::try_from(jm).map_err(|_| DomainError::InvalidJalaliDate {
        year: jy,
        month: 0,
        day: 0,
    })?;
    let day = u32::try_from(jd).map_err(|_| DomainError::InvalidJalaliDate {
        year: jy,
        month,
        day: 0,
    })?;
    Ok(JalaliDate {
        year: jy,
        month,
        day,
    })
}

/// Returns `true` if `jy` is a Jalali leap year (Esfand has 30 days).
pub fn is_jalali_leap_year(jy: i32) -> Result<bool, DomainError> {
    Ok(jal_cal(jy)?.leap == 0)
}

/// Returns the number of days in a Jalali month (`1..=12`).
pub fn jalali_month_days(jy: i32, jm: u32) -> Result<u32, DomainError> {
    match jm {
        1..=6 => Ok(31),
        7..=11 => Ok(30),
        12 => {
            if is_jalali_leap_year(jy)? {
                Ok(30)
            } else {
                Ok(29)
            }
        }
        _ => Err(DomainError::InvalidJalaliDate {
            year: jy,
            month: jm,
            day: 1,
        }),
    }
}

impl JalaliDate {
    /// Constructs a validated Jalali date.
    pub fn new(year: i32, month: u32, day: u32) -> Result<Self, DomainError> {
        let max_day = jalali_month_days(year, month)?;
        if day == 0 || day > max_day {
            return Err(DomainError::InvalidJalaliDate { year, month, day });
        }
        Ok(Self { year, month, day })
    }

    /// Converts a Gregorian `NaiveDate` to its exact Jalali equivalent.
    pub fn from_gregorian(date: NaiveDate) -> Result<Self, DomainError> {
        let gm = i32::try_from(date.month()).map_err(|_| DomainError::InvalidGregorianDate {
            year: date.year(),
            month: date.month(),
            day: date.day(),
        })?;
        let gd = i32::try_from(date.day()).map_err(|_| DomainError::InvalidGregorianDate {
            year: date.year(),
            month: date.month(),
            day: date.day(),
        })?;
        d2j(g2d(date.year(), gm, gd))
    }

    /// Converts this Jalali date back to a Gregorian `NaiveDate`.
    pub fn to_gregorian(self) -> Result<NaiveDate, DomainError> {
        Self::new(self.year, self.month, self.day)?;
        let jm = i32::try_from(self.month).map_err(|_| DomainError::InvalidJalaliDate {
            year: self.year,
            month: self.month,
            day: self.day,
        })?;
        let jd = i32::try_from(self.day).map_err(|_| DomainError::InvalidJalaliDate {
            year: self.year,
            month: self.month,
            day: self.day,
        })?;
        d2g(j2d(self.year, jm, jd)?)
    }

    /// Adds `years` clamping `Esfand 30` in a leap year down to `Esfand 29` in a common year.
    pub fn add_years_clamped(self, years: i32) -> Result<Self, DomainError> {
        let new_year = self
            .year
            .checked_add(years)
            .ok_or(DomainError::ArithmeticOverflow)?;
        let max_day = jalali_month_days(new_year, self.month)?;
        Ok(Self {
            year: new_year,
            month: self.month,
            day: self.day.min(max_day),
        })
    }

    /// Persian name of this date's month.
    #[must_use]
    pub fn month_name_fa(self) -> &'static str {
        match self.month {
            1..=12 => JALALI_MONTH_NAMES_FA[(self.month - 1) as usize],
            _ => "",
        }
    }

    /// Persian weekday name for a Gregorian date.
    #[must_use]
    pub fn weekday_name_fa(weekday: Weekday) -> &'static str {
        JALALI_WEEKDAY_NAMES_FA[weekday.num_days_from_monday() as usize]
    }
}

impl fmt::Display for JalaliDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}/{:02}/{:02}", self.year, self.month, self.day)
    }
}

/// Formats a Gregorian accounting date according to the user's preferred calendar.
pub fn format_date_for_calendar(
    date: NaiveDate,
    calendar: CalendarType,
) -> Result<String, DomainError> {
    match calendar {
        CalendarType::Gregorian => Ok(date.format("%Y-%m-%d").to_string()),
        CalendarType::Jalali => Ok(JalaliDate::from_gregorian(date)?.to_string()),
    }
}
