//! Current date, timezone and Persian date formatting.
//!
//! `chrono::Local` asks the operating system for the local timezone, so the
//! menu bar follows the user's system clock and DST rules automatically.

use chrono::{Datelike, Local};

use crate::calendar::{format_menu_bar, JalaliDate};

/// The current Jalali date in the system's local timezone.
///
/// Development/verification builds can pin the date with
/// `JALALI_VERIFY_TODAY=1405-09-29` (a Jalali `year-month-day`) so snapshots
/// can be compared against a reference captured on a different day.
pub fn today() -> JalaliDate {
    if let Ok(value) = std::env::var("JALALI_VERIFY_TODAY") {
        let parts: Vec<i32> = value.split('-').filter_map(|part| part.parse().ok()).collect();
        if let [year, month, day] = parts[..] {
            if let Some(date) = JalaliDate::new(year, month as u8, day as u8) {
                return date;
            }
        }
    }
    let now = Local::now().date_naive();
    JalaliDate::from_gregorian(now.year(), now.month() as u8, now.day() as u8)
}

/// Text shown in the macOS menu bar, e.g. `یکشنبه ۲۹ آذر`.
pub fn menu_bar_title() -> String {
    format_menu_bar(today())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn today_round_trips_to_the_local_gregorian_date() {
        let now = Local::now().date_naive();
        let jalali = today();
        assert_eq!(
            jalali.to_gregorian(),
            (now.year(), now.month() as u8, now.day() as u8)
        );
    }

    #[test]
    fn menu_bar_title_contains_persian_numerals() {
        let title = menu_bar_title();
        assert!(title.chars().any(|c| ('۰'..='۹').contains(&c)));
        assert!(title.contains(' '));
    }
}
