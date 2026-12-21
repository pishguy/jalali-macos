//! Persian (Jalali / Solar Hijri) calendar arithmetic.
//!
//! This module is deliberately free of any macOS or UI dependency so that it
//! can be unit-tested on its own.  The conversion algorithm is the
//! well-tested arithmetic 33-year-cycle algorithm used by `jalaali-js`
//! (Borkowski's algorithm), valid for Jalali years -61..=3177.

use std::fmt;

pub const MONTH_NAMES: [&str; 12] = [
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

/// Weekday names indexed Saturday-first (the Persian week starts on Saturday).
pub const WEEKDAY_NAMES: [&str; 7] = [
    "شنبه",
    "یکشنبه",
    "دوشنبه",
    "سه‌شنبه",
    "چهارشنبه",
    "پنجشنبه",
    "جمعه",
];

/// Short weekday letters used in the calendar header, Saturday-first.
#[allow(dead_code)]
pub const WEEKDAY_LETTERS: [&str; 7] = ["ش", "ی", "د", "س", "چ", "پ", "ج"];

/// Gregorian month names in Persian, indexed 0 = January.
pub const GREGORIAN_MONTH_NAMES: [&str; 12] = [
    "ژانویه",
    "فوریه",
    "مارس",
    "آوریل",
    "مه",
    "ژوئن",
    "ژوئیه",
    "اوت",
    "سپتامبر",
    "اکتبر",
    "نوامبر",
    "دسامبر",
];

const BREAKS: [i32; 20] = [
    -61, 9, 38, 199, 426, 686, 756, 818, 1111, 1181, 1210, 1635, 2060, 2097, 2192, 2262, 2324,
    2394, 2456, 3178,
];

/// A date in the Solar Hijri (Jalali) calendar.
///
/// `month` is 1-based (1 = Farvardin .. 12 = Esfand) and `day` is 1-based.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JalaliDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl JalaliDate {
    /// Construct a date, validating month and day ranges.
    ///
    pub fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        if !(1..=12).contains(&month) || day == 0 {
            return None;
        }
        if day > month_length(year, month) {
            return None;
        }
        Some(Self { year, month, day })
    }

    /// Weekday of this date, Saturday-first (0 = Saturday .. 6 = Friday).
    pub fn weekday_saturday_first(self) -> u8 {
        weekday_saturday_first(self)
    }

    /// Persian weekday name, e.g. `یکشنبه`.
    pub fn weekday_name(self) -> &'static str {
        WEEKDAY_NAMES[self.weekday_saturday_first() as usize]
    }

    /// Persian month name, e.g. `آذر`.
    pub fn month_name(self) -> &'static str {
        MONTH_NAMES[(self.month - 1) as usize]
    }

    /// The equivalent Gregorian date as `(year, month, day)`.
    pub fn to_gregorian(self) -> (i32, u8, u8) {
        jdn_to_gregorian(jalali_to_jdn(self.year, self.month, self.day))
    }

    /// Convert from a Gregorian date.
    pub fn from_gregorian(year: i32, month: u8, day: u8) -> Self {
        jdn_to_jalali(gregorian_to_jdn(year, month, day))
    }
}

impl fmt::Display for JalaliDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} {}",
            persian_num(self.year),
            self.month_name(),
            persian_num(self.day as i32)
        )
    }
}

struct JalCal {
    /// 0 means a leap year, otherwise the number of years until the next leap.
    leap: i32,
    gregorian_year: i32,
    /// Day of March on which Farvardin 1 falls.
    march: i32,
}

fn jal_cal(jalali_year: i32, without_leap: bool) -> JalCal {
    assert!(
        jalali_year >= BREAKS[0] && jalali_year < BREAKS[BREAKS.len() - 1],
        "Jalali year {jalali_year} out of supported range"
    );

    let gregorian_year = jalali_year + 621;
    let mut leap_j = -14;
    let mut previous_break = BREAKS[0];
    let mut jump = 0;

    for &next_break in &BREAKS[1..] {
        jump = next_break - previous_break;
        if jalali_year < next_break {
            break;
        }
        leap_j += (jump / 33) * 8 + ((jump % 33) / 4);
        previous_break = next_break;
    }

    let mut n = jalali_year - previous_break;
    leap_j += (n / 33) * 8 + (((n % 33) + 3) / 4);
    if jump % 33 == 4 && jump - n == 4 {
        leap_j += 1;
    }

    let leap_g = gregorian_year / 4 - (((gregorian_year / 100) + 1) * 3) / 4 - 150;
    let march = 20 + leap_j - leap_g;

    let mut leap = 0;
    if !without_leap {
        if jump - n < 6 {
            n = n - jump + ((jump + 4) / 33) * 33;
        }
        leap = (((n + 1) % 33) - 1) % 4;
        if leap == -1 {
            leap = 4;
        }
    }

    JalCal {
        leap,
        gregorian_year,
        march,
    }
}

/// Whether the given Jalali year has 366 days (Esfand has 30 days).
pub fn is_leap_year(year: i32) -> bool {
    jal_cal(year, false).leap == 0
}

/// Number of days in a Jalali month (1-based month).
pub fn month_length(year: i32, month: u8) -> u8 {
    assert!((1..=12).contains(&month), "month out of range");
    match month {
        1..=6 => 31,
        7..=11 => 30,
        12 => {
            if is_leap_year(year) {
                30
            } else {
                29
            }
        }
        _ => unreachable!(),
    }
}

/// Number of days in a Jalali year.
#[allow(dead_code)]
pub fn year_length(year: i32) -> u16 {
    if is_leap_year(year) {
        366
    } else {
        365
    }
}

/// Convert a Gregorian date to a Julian Day Number.
pub fn gregorian_to_jdn(year: i32, month: u8, day: u8) -> i64 {
    let a = (14 - month as i32) / 12;
    let y = year + 4800 - a;
    let m = month as i32 + 12 * a - 3;
    day as i64 + (153 * m as i64 + 2) / 5 + 365 * y as i64 + y as i64 / 4 - y as i64 / 100
        + y as i64 / 400
        - 32045
}

/// Convert a Julian Day Number to a Gregorian date.
pub fn jdn_to_gregorian(jdn: i64) -> (i32, u8, u8) {
    let a = jdn + 32044;
    let b = (4 * a + 3) / 146097;
    let c = a - (146097 * b) / 4;
    let d = (4 * c + 3) / 1461;
    let e = c - (1461 * d) / 4;
    let m = (5 * e + 2) / 153;
    let day = (e - (153 * m + 2) / 5 + 1) as u8;
    let month = (m + 3 - 12 * (m / 10)) as u8;
    let year = (100 * b + d - 4800 + m / 10) as i32;
    (year, month, day)
}

/// Convert a Jalali date to a Julian Day Number.
pub fn jalali_to_jdn(year: i32, month: u8, day: u8) -> i64 {
    let r = jal_cal(year, true);
    let m = month as i32;
    gregorian_to_jdn(r.gregorian_year, 3, r.march as u8) + (m - 1) as i64 * 31
        - (m / 7) as i64 * (m - 7) as i64
        + day as i64
        - 1
}

/// Convert a Julian Day Number to a Jalali date.
pub fn jdn_to_jalali(jdn: i64) -> JalaliDate {
    let (gregorian_year, _, _) = jdn_to_gregorian(jdn);
    let mut jalali_year = gregorian_year - 621;
    let r = jal_cal(jalali_year, false);
    let jdn_farvardin = gregorian_to_jdn(r.gregorian_year, 3, r.march as u8);
    let mut k = jdn - jdn_farvardin;
    let month;
    let day;

    if k >= 0 {
        if k <= 185 {
            month = 1 + (k / 31) as u8;
            day = ((k % 31) + 1) as u8;
            return JalaliDate {
                year: jalali_year,
                month,
                day,
            };
        } else {
            k -= 186;
        }
    } else {
        jalali_year -= 1;
        k += 179;
        if r.leap == 1 {
            k += 1;
        }
    }

    month = 7 + (k / 30) as u8;
    day = ((k % 30) + 1) as u8;
    JalaliDate {
        year: jalali_year,
        month,
        day,
    }
}

/// Collapse a Gregorian timestamp into the Jalali date it belongs to.
#[allow(dead_code)]
pub fn from_gregorian(year: i32, month: u8, day: u8) -> JalaliDate {
    JalaliDate::from_gregorian(year, month, day)
}

/// Weekday index, Saturday-first (0 = Saturday .. 6 = Friday).
///
/// The Julian Day Number is congruent to the weekday; JDN 2451545
/// (2000-01-01) was a Saturday, which gives the `+ 2` offset below.
pub fn weekday_saturday_first(date: JalaliDate) -> u8 {
    let jdn = jalali_to_jdn(date.year, date.month, date.day);
    ((jdn + 2).rem_euclid(7)) as u8
}

/// Column (0 = Saturday, rightmost in an RTL grid) of the first day of a month.
pub fn first_day_column(year: i32, month: u8) -> u8 {
    weekday_saturday_first(JalaliDate {
        year,
        month,
        day: 1,
    })
}

/// Number of week rows needed to display a month (5 or 6).
pub fn week_rows(year: i32, month: u8) -> u8 {
    let cells = first_day_column(year, month) as u16 + month_length(year, month) as u16;
    cells.div_ceil(7) as u8
}

/// Move `delta` months from `(year, month)`, normalising the year.
pub fn shift_month(year: i32, month: u8, delta: i32) -> (i32, u8) {
    let zero_based = year * 12 + (month as i32 - 1) + delta;
    (
        zero_based.div_euclid(12),
        (zero_based.rem_euclid(12) + 1) as u8,
    )
}

/// Convert one ASCII/Persian digit string to Persian numerals.
pub fn persian_digits(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            '0'..='9' => char::from_u32('۰' as u32 + (c as u32 - '0' as u32)).unwrap(),
            other => other,
        })
        .collect()
}

/// Format an integer with Persian numerals (Latin minus sign kept).
pub fn persian_num(value: i32) -> String {
    persian_digits(&value.to_string())
}

/// Menu bar label, e.g. `یکشنبه ۲۹ آذر`.
pub fn format_menu_bar(date: JalaliDate) -> String {
    format!(
        "{} {} {}",
        date.weekday_name(),
        persian_num(date.day as i32),
        date.month_name()
    )
}

/// Popover header, e.g. `آذر ۱۴۰۵`.
pub fn format_month_header(year: i32, month: u8) -> String {
    format!(
        "{} {}",
        MONTH_NAMES[(month - 1) as usize],
        persian_num(year)
    )
}

/// Gregorian day and month in Persian, e.g. `۲۷ نوامبر` (shown under each
/// Jalali day number in the calendar grid).
pub fn format_gregorian_short(month: u8, day: u8) -> String {
    format!(
        "{} {}",
        persian_num(day as i32),
        GREGORIAN_MONTH_NAMES[(month - 1) as usize]
    )
}

/// Full Gregorian date in Persian, e.g. `۲۰ دسامبر ۲۰۲۶`.
pub fn format_gregorian_long(year: i32, month: u8, day: u8) -> String {
    format!(
        "{} {} {}",
        persian_num(day as i32),
        GREGORIAN_MONTH_NAMES[(month - 1) as usize],
        persian_num(year)
    )
}

/// Subtitle of the popover, e.g.
/// `۲۹ آذر ۱۴۰۵ مصادف با ۲۰ دسامبر ۲۰۲۶`.
pub fn format_today_subtitle(date: JalaliDate) -> String {
    let (year, month, day) = date.to_gregorian();
    format!(
        "{} {} {} مصادف با {}",
        persian_num(date.day as i32),
        date.month_name(),
        persian_num(date.year),
        format_gregorian_long(year, month, day)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(y: i32, m: u8, d: u8) -> JalaliDate {
        JalaliDate::from_gregorian(y, m, d)
    }

    #[test]
    fn gregorian_to_jalali_known_dates() {
        assert_eq!(
            g(1979, 2, 11),
            JalaliDate {
                year: 1357,
                month: 11,
                day: 22
            }
        );
        assert_eq!(
            g(2024, 3, 20),
            JalaliDate {
                year: 1403,
                month: 1,
                day: 1
            }
        );
        assert_eq!(
            g(2026, 3, 21),
            JalaliDate {
                year: 1405,
                month: 1,
                day: 1
            }
        );
        // The example in the brief: Sunday 29 Azar.
        assert_eq!(
            g(2026, 12, 20),
            JalaliDate {
                year: 1405,
                month: 9,
                day: 29
            }
        );
        // One day before Nowruz belongs to the previous year.
        assert_eq!(
            g(2024, 3, 19),
            JalaliDate {
                year: 1402,
                month: 12,
                day: 29
            }
        );
        assert_eq!(
            g(2025, 3, 20),
            JalaliDate {
                year: 1403,
                month: 12,
                day: 30
            }
        );
    }

    #[test]
    fn jalali_to_gregorian_known_dates() {
        assert_eq!(
            JalaliDate::new(1403, 1, 1).unwrap().to_gregorian(),
            (2024, 3, 20)
        );
        assert_eq!(
            JalaliDate::new(1405, 1, 1).unwrap().to_gregorian(),
            (2026, 3, 21)
        );
        assert_eq!(
            JalaliDate::new(1405, 9, 29).unwrap().to_gregorian(),
            (2026, 12, 20)
        );
        assert_eq!(
            JalaliDate::new(1357, 11, 22).unwrap().to_gregorian(),
            (1979, 2, 11)
        );
    }

    #[test]
    fn round_trip_through_jdn() {
        // Every day over more than a century of Gregorian dates.
        let start = gregorian_to_jdn(1925, 1, 1);
        let end = gregorian_to_jdn(2075, 12, 31);
        for jdn in start..=end {
            let jalali = jdn_to_jalali(jdn);
            let (y, m, d) = jdn_to_gregorian(jdn);
            assert_eq!(JalaliDate::from_gregorian(y, m, d), jalali, "jdn {jdn}");
            assert_eq!(jalali_to_jdn(jalali.year, jalali.month, jalali.day), jdn);
            assert!(jalali.day >= 1 && jalali.day <= month_length(jalali.year, jalali.month));
        }
    }

    #[test]
    fn leap_years() {
        // Known leap years in the 33-year cycle.
        for year in [
            1358, 1362, 1366, 1370, 1375, 1379, 1383, 1387, 1391, 1395, 1399, 1403, 1408, 1412,
        ] {
            assert!(is_leap_year(year), "{year} should be leap");
        }
        for year in [1400, 1401, 1402, 1404, 1405, 1406, 1407, 1409] {
            assert!(!is_leap_year(year), "{year} should not be leap");
        }
        // Leap years are 366 days, others 365.
        assert_eq!(year_length(1403), 366);
        assert_eq!(year_length(1404), 365);
    }

    #[test]
    fn month_lengths() {
        for month in 1..=6 {
            assert_eq!(month_length(1405, month), 31);
        }
        for month in 7..=11 {
            assert_eq!(month_length(1405, month), 30);
        }
        assert_eq!(month_length(1403, 12), 30); // leap
        assert_eq!(month_length(1404, 12), 29); // common
    }

    #[test]
    fn invalid_dates_are_rejected() {
        assert!(JalaliDate::new(1405, 0, 1).is_none());
        assert!(JalaliDate::new(1405, 13, 1).is_none());
        assert!(JalaliDate::new(1405, 1, 32).is_none());
        assert!(JalaliDate::new(1405, 12, 30).is_none()); // 1405 is common
        assert!(JalaliDate::new(1403, 12, 30).is_some()); // 1403 is leap
        assert!(JalaliDate::new(1405, 7, 31).is_none());
    }

    #[test]
    fn weekdays_match_chrono() {
        use chrono::{Datelike, NaiveDate, Weekday};
        let mut jdn = gregorian_to_jdn(1990, 1, 1);
        while jdn <= gregorian_to_jdn(2050, 12, 31) {
            let (y, m, d) = jdn_to_gregorian(jdn);
            let jalali = jdn_to_jalali(jdn);
            let chrono_date = NaiveDate::from_ymd_opt(y, m as u32, d as u32).unwrap();
            let expected = match chrono_date.weekday() {
                Weekday::Sat => 0,
                Weekday::Sun => 1,
                Weekday::Mon => 2,
                Weekday::Tue => 3,
                Weekday::Wed => 4,
                Weekday::Thu => 5,
                Weekday::Fri => 6,
            };
            assert_eq!(jalali.weekday_saturday_first(), expected, "{jalali:?}");
            jdn += 1;
        }
    }

    #[test]
    fn saturday_first_positioning() {
        // 1405-01-01 (2026-03-21) was a Saturday: first column.
        assert_eq!(first_day_column(1405, 1), 0);
        // 1405-09-01 (2026-11-22) was a Sunday: second column.
        assert_eq!(
            JalaliDate::new(1405, 9, 1)
                .unwrap()
                .weekday_saturday_first(),
            1
        );
        assert_eq!(first_day_column(1405, 9), 1);
        // Every month's first day lands in 0..=6 and rows fit the days.
        for year in 1390..=1420 {
            for month in 1..=12 {
                let col = first_day_column(year, month);
                assert!(col < 7);
                let rows = week_rows(year, month);
                assert!(rows == 5 || rows == 6);
                assert!(col as u16 + month_length(year, month) as u16 <= rows as u16 * 7);
                assert!(col as u16 + month_length(year, month) as u16 > (rows as u16 - 1) * 7);
            }
        }
    }

    #[test]
    fn friday_is_last_column() {
        // 2024-03-22 was a Friday, and it is 1403-01-03.
        let date = g(2024, 3, 22);
        assert_eq!(
            date,
            JalaliDate {
                year: 1403,
                month: 1,
                day: 3
            }
        );
        assert_eq!(date.weekday_saturday_first(), 6);
        assert_eq!(date.weekday_name(), "جمعه");
        assert_eq!(first_day_column(1403, 1), 4); // Wednesday
    }

    #[test]
    fn month_navigation_and_year_transition() {
        assert_eq!(shift_month(1405, 12, 1), (1406, 1)); // Esfand -> Farvardin
        assert_eq!(shift_month(1406, 1, -1), (1405, 12)); // Farvardin -> Esfand
        assert_eq!(shift_month(1405, 1, -1), (1404, 12));
        assert_eq!(shift_month(1405, 6, 6), (1405, 12));
        assert_eq!(shift_month(1405, 1, 12), (1406, 1));
        assert_eq!(shift_month(1405, 1, -13), (1403, 12));
    }

    #[test]
    fn persian_numerals() {
        assert_eq!(persian_num(1405), "۱۴۰۵");
        assert_eq!(persian_num(29), "۲۹");
        assert_eq!(persian_num(0), "۰");
        assert_eq!(persian_digits("1234567890"), "۱۲۳۴۵۶۷۸۹۰");
        assert_eq!(persian_digits("abc 42"), "abc ۴۲");
    }

    #[test]
    fn menu_bar_formatting() {
        let sunday = JalaliDate::new(1405, 9, 29).unwrap();
        assert_eq!(sunday.weekday_name(), "یکشنبه");
        assert_eq!(format_menu_bar(sunday), "یکشنبه ۲۹ آذر");
        let friday = JalaliDate::new(1405, 9, 27).unwrap();
        assert_eq!(format_menu_bar(friday), "جمعه ۲۷ آذر");
    }

    #[test]
    fn header_formatting() {
        assert_eq!(format_month_header(1405, 9), "آذر ۱۴۰۵");
        assert_eq!(format_month_header(1406, 1), "فروردین ۱۴۰۶");
    }

    #[test]
    fn gregorian_formatting() {
        assert_eq!(format_gregorian_short(11, 27), "۲۷ نوامبر");
        assert_eq!(format_gregorian_short(12, 20), "۲۰ دسامبر");
        assert_eq!(format_gregorian_short(3, 21), "۲۱ مارس");
        assert_eq!(format_gregorian_long(2026, 12, 20), "۲۰ دسامبر ۲۰۲۶");
        assert_eq!(GREGORIAN_MONTH_NAMES[0], "ژانویه");
        assert_eq!(GREGORIAN_MONTH_NAMES[11], "دسامبر");
    }

    #[test]
    fn today_subtitle_matches_the_reference_design() {
        let sunday = JalaliDate::new(1405, 9, 29).unwrap();
        assert_eq!(
            format_today_subtitle(sunday),
            "۲۹ آذر ۱۴۰۵ مصادف با ۲۰ دسامبر ۲۰۲۶"
        );
        let nowruz = JalaliDate::new(1405, 1, 1).unwrap();
        assert_eq!(
            format_today_subtitle(nowruz),
            "۱ فروردین ۱۴۰۵ مصادف با ۲۱ مارس ۲۰۲۶"
        );
    }
}
