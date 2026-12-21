//! Holidays and occasions for the current Jalali year.
//!
//! The raw data comes from <https://www.time.ir/event-year> and is baked into
//! [`crate::events_data`] by `scripts/fetch_events.py`, so the app works
//! offline and never waits on the network while drawing the calendar.
//!
//! A day is classified as:
//! * [`DayMarker::Holiday`] when time.ir flags at least one event on it as an
//!   official holiday (`is_holiday`), e.g. Nowruz or Eid al-Fitr. Together
//!   with Fridays these are the red "تعطیل رسمی" cells.
//! * [`DayMarker::Religious`] when it only carries Hijri-calendar occasions
//!   (births, martyrdom commemorations, ...). These are the green
//!   "ولادت و مناسبت مذهبی" cells.
//! * [`DayMarker::None`] otherwise. Other observances (Yalda, Teachers' Day,
//!   ...) are still returned by [`events_on`] so the UI can show them as a
//!   tooltip, but they do not change the cell's outline.

use crate::events_data::EVENTS;

pub use crate::events_data::EVENTS_YEAR as DATA_YEAR;

/// How an event is categorised for display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    /// Official day off (تعطیل رسمی).
    Holiday,
    /// Occasion from the Hijri calendar (ولادت و مناسبت مذهبی).
    Religious,
    /// Cultural, national or international observance.
    Other,
}

/// One holiday or occasion on a specific Jalali date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub title: &'static str,
    pub kind: EventKind,
}

/// Marker a day earns from the events data (Fridays are handled separately by
/// the grid because they are weekly holidays).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayMarker {
    None,
    Religious,
    Holiday,
}

/// Whether the bundled dataset covers `year`.
pub fn has_data_for_year(year: i32) -> bool {
    year == DATA_YEAR
}

/// All events (holidays, religious occasions and other observances) on a date.
pub fn events_on(year: i32, month: u8, day: u8) -> Vec<&'static Event> {
    if !has_data_for_year(year) {
        return Vec::new();
    }
    EVENTS
        .iter()
        .filter(|event| event.month == month && event.day == day)
        .collect()
}

/// The cell marker for a day: holiday beats religious beats none.
pub fn marker(year: i32, month: u8, day: u8) -> DayMarker {
    let mut marker = DayMarker::None;
    for event in events_on(year, month, day) {
        match event.kind {
            EventKind::Holiday => return DayMarker::Holiday,
            EventKind::Religious => marker = DayMarker::Religious,
            EventKind::Other => {}
        }
    }
    marker
}

/// Every event in a month, sorted by day.
#[allow(dead_code)] // exercised by the tests; useful for event lists
pub fn events_in_month(year: i32, month: u8) -> Vec<&'static Event> {
    if !has_data_for_year(year) {
        return Vec::new();
    }
    EVENTS
        .iter()
        .filter(|event| event.month == month)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::{month_length, JalaliDate};

    #[test]
    fn bundled_year_is_1405_and_not_empty() {
        assert_eq!(DATA_YEAR, 1405);
        assert!(EVENTS.len() > 200);
        assert!(has_data_for_year(1405));
        assert!(!has_data_for_year(1404));
        assert!(!has_data_for_year(1406));
    }

    #[test]
    fn every_event_has_a_valid_date_and_is_sorted() {
        let mut previous = (0u8, 0u8);
        for event in EVENTS {
            assert_eq!(event.year, DATA_YEAR);
            assert!((1..=12).contains(&event.month), "{event:?}");
            assert!(
                (1..=month_length(event.year, event.month)).contains(&event.day),
                "{event:?}"
            );
            assert!(!event.title.is_empty());
            let key = (event.month, event.day);
            assert!(key >= previous, "events out of order at {event:?}");
            previous = key;
        }
    }

    #[test]
    fn azar_1405_matches_the_reference_design() {
        // Green cells in the reference screenshot.
        assert_eq!(marker(1405, 9, 9), DayMarker::Religious); // ولادت حضرت فاطمه زهرا (س)
        assert_eq!(marker(1405, 9, 22), DayMarker::Religious); // شهادت امام علی النقی (ع)
        // Today in the reference screenshot: 29 Azar 1405.
        assert_eq!(marker(1405, 9, 29), DayMarker::Religious); // ولادت امام محمد تقی (ع)
        // 27 Azar is a Friday (red by weekday) and not an event day.
        assert_eq!(marker(1405, 9, 27), DayMarker::None);
        assert_eq!(JalaliDate::new(1405, 9, 27).unwrap().weekday_saturday_first(), 6);
        // Yalda (30 Azar) is an observance, not a holiday or religious occasion.
        assert_eq!(marker(1405, 9, 30), DayMarker::None);
        assert!(events_on(1405, 9, 30)
            .iter()
            .any(|event| event.title.contains("یلدا")));
        // 1 Azar (آذر جشن) is not marked either.
        assert_eq!(marker(1405, 9, 1), DayMarker::None);
    }

    #[test]
    fn official_holidays_win_over_religious_occasions() {
        // 25 Farvardin: شهادت امام جعفر صادق (ع) is an official holiday.
        assert_eq!(marker(1405, 1, 25), DayMarker::Holiday);
        // 1 Farvardin: Nowruz and Eid al-Fitr.
        assert_eq!(marker(1405, 1, 1), DayMarker::Holiday);
        // 6 Khordad: Eid al-Qurban (عید سعید قربان).
        assert_eq!(marker(1405, 3, 6), DayMarker::Holiday);
        // 22 Bahman: Victory of the Islamic Revolution.
        assert_eq!(marker(1405, 11, 22), DayMarker::Holiday);
        // 13 Farvardin: Nature Day.
        assert_eq!(marker(1405, 1, 13), DayMarker::Holiday);
        // 1 Khordad is only an observance.
        assert_eq!(marker(1405, 3, 1), DayMarker::None);
    }

    #[test]
    fn known_event_titles_are_present() {
        let titles = |month, day| -> Vec<&'static str> {
            events_on(1405, month, day)
                .into_iter()
                .map(|event| event.title)
                .collect()
        };
        assert!(titles(9, 29)
            .iter()
            .any(|title| title.contains("ولادت امام محمد تقی")));
        assert!(titles(9, 9)
            .iter()
            .any(|title| title.contains("ولادت حضرت فاطمه زهرا")));
        assert!(titles(9, 22)
            .iter()
            .any(|title| title.contains("شهادت امام علی النقی")));
        assert!(titles(1, 1)
            .iter()
            .any(|title| title.contains("نوروز")));
        assert!(titles(12, 29)
            .iter()
            .any(|title| title.contains("نفت")));
    }

    #[test]
    fn other_years_have_no_events() {
        assert!(events_on(1406, 1, 1).is_empty());
        assert!(events_in_month(1404, 9).is_empty());
        assert_eq!(marker(1406, 1, 1), DayMarker::None);
        assert_eq!(marker(1405, 13, 1), DayMarker::None);
        assert_eq!(marker(1405, 9, 31), DayMarker::None);
    }

    #[test]
    fn month_queries_return_everything_for_that_month() {
        let azar = events_in_month(1405, 9);
        assert!(!azar.is_empty());
        assert!(azar.iter().all(|event| event.month == 9));
        // 46 religious days in the year means Azar alone has several.
        let religious_days = (1..=month_length(1405, 9))
            .filter(|&day| marker(1405, 9, day) == DayMarker::Religious)
            .count();
        assert!(religious_days >= 3, "religious days in Azar: {religious_days}");
    }
}
