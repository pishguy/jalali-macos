//! User-written events: any number of event records per Jalali day, stored
//! in `NSUserDefaults`.
//!
//! An event record is the user's own text for a day, the local time it was
//! written and an optional clock time for the event itself, added by
//! right-clicking the day cell and edited on the event page. Unlike the
//! bundled time.ir occasions it is not read-only data: it is kept in
//! `NSUserDefaults` under [`USER_EVENTS_DEFAULTS_KEY`] as a dictionary
//! mapping `year-month-day` strings to an array of records (dictionaries with
//! a `title`, a `time` and an optional `at`), so it survives relaunches. Values written by
//! older versions (one string per day, possibly several lines, or an array of
//! plain strings) are read as records without a time and rewritten in the
//! current format on the next change.

use std::cell::RefCell;
use std::collections::BTreeMap;

use objc2::runtime::AnyObject;
use objc2::Message;
use objc2_foundation::{NSArray, NSDictionary, NSString, NSUserDefaults};

use crate::calendar::JalaliDate;

/// `NSUserDefaults` key holding the user's day records.
pub const USER_EVENTS_DEFAULTS_KEY: &str = "CalendarUserEvents";

/// Keys of a stored record dictionary.
const RECORD_TITLE_KEY: &str = "title";
const RECORD_TIME_KEY: &str = "time";
const RECORD_AT_KEY: &str = "at";
const RECORD_NOTIFY_MINUTES_KEY: &str = "notifyMinutes";

/// One event written by the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserEventRecord {
    pub title: String,
    /// Local time the record was written as `HH:mm`; empty for records saved
    /// by older versions.
    pub time: String,
    /// Optional clock time of the event itself as `HH:mm`, chosen by the
    /// user; its alarm fires at this time minus the configured lead time.
    pub at: Option<String>,
    /// Optional per-event lead time in minutes before `at`. When `None`, the
    /// global notifications setting is used.
    pub notify_minutes: Option<i64>,
}

impl UserEventRecord {
    /// A record with the current local time.
    pub fn now(title: &str) -> Self {
        Self {
            title: title.to_string(),
            time: now_time(),
            at: None,
            notify_minutes: None,
        }
    }

    /// Whether the record carries anything to show.
    pub fn is_empty(&self) -> bool {
        self.title.trim().is_empty()
    }
}

/// Current local time as `HH:mm` (24-hour clock).
pub fn now_time() -> String {
    chrono::Local::now().format("%H:%M").to_string()
}

/// Stable storage key of a date, e.g. `1405-9-29`.
fn date_key(date: JalaliDate) -> String {
    format!("{}-{}-{}", date.year, date.month, date.day)
}

/// Split an older stored string value into records: one non-empty line per
/// record, without a time.
fn records_from_text(text: &str) -> Vec<UserEventRecord> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| UserEventRecord {
            title: line.to_string(),
            time: String::new(),
            at: None,
            notify_minutes: None,
        })
        .collect()
}

/// Read a string stored under `key` in a record dictionary.
fn stored_string(dictionary: &NSDictionary, key: &str) -> Option<String> {
    let key = NSString::from_str(key);
    let value = dictionary.objectForKey(as_any_object(&*key))?;
    // SAFETY: only strings are stored under the record keys.
    let value: objc2::rc::Retained<NSString> =
        unsafe { objc2::rc::Retained::cast_unchecked(value) };
    Some(value.to_string())
}

/// Read an integer stored under `key` in a record dictionary (stored as a
/// string for property-list compatibility with the existing dictionary type).
fn stored_i64(dictionary: &NSDictionary, key: &str) -> Option<i64> {
    stored_string(dictionary, key)?.trim().parse().ok()
}

/// In-memory copy of the user's records, written through to `NSUserDefaults`
/// on every change.
pub struct UserEvents {
    records: RefCell<BTreeMap<String, Vec<UserEventRecord>>>,
    persist: bool,
}

impl UserEvents {
    /// Load the records saved in the app's defaults domain.
    pub fn load() -> Self {
        let defaults = NSUserDefaults::standardUserDefaults();
        let key = NSString::from_str(USER_EVENTS_DEFAULTS_KEY);
        let mut records = BTreeMap::new();
        if let Some(dictionary) = defaults.dictionaryForKey(&key) {
            for key in dictionary.allKeys().iter() {
                let Some(value) = dictionary.objectForKey(&key) else {
                    continue;
                };
                let mut day: Vec<UserEventRecord> = Vec::new();
                if let Some(array) = value.downcast_ref::<NSArray>() {
                    for entry in array.iter() {
                        if let Some(record) = entry.downcast_ref::<NSDictionary>() {
                            // Current format: {title, time}.
                            let title = stored_string(record, RECORD_TITLE_KEY)
                                .unwrap_or_default()
                                .trim()
                                .to_string();
                            if title.is_empty() {
                                continue;
                            }
                            let at = stored_string(record, RECORD_AT_KEY)
                                .map(|at| at.trim().to_string())
                                .filter(|at| !at.is_empty());
                            let notify_minutes = stored_i64(record, RECORD_NOTIFY_MINUTES_KEY)
                                .filter(|minutes| *minutes >= 0);
                            day.push(UserEventRecord {
                                title,
                                time: stored_string(record, RECORD_TIME_KEY).unwrap_or_default(),
                                at,
                                notify_minutes,
                            });
                        } else if let Some(text) = entry.downcast_ref::<NSString>() {
                            // Older array format: plain title strings.
                            day.extend(records_from_text(&text.to_string()));
                        }
                    }
                } else if let Some(text) = value.downcast_ref::<NSString>() {
                    // Oldest format: one (possibly multi-line) string per day.
                    day.extend(records_from_text(&text.to_string()));
                }
                if !day.is_empty() {
                    records.insert(key.to_string(), day);
                }
            }
        }
        Self {
            records: RefCell::new(records),
            persist: true,
        }
    }

    /// A copy that never touches `NSUserDefaults`, for unit tests.
    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            records: RefCell::new(BTreeMap::new()),
            persist: false,
        }
    }

    /// The records written for `date`, in order.
    pub fn get(&self, date: JalaliDate) -> Vec<UserEventRecord> {
        self.records
            .borrow()
            .get(&date_key(date))
            .cloned()
            .unwrap_or_default()
    }

    /// Every day with records, as `(year-month-day key, records)`.
    pub fn all(&self) -> Vec<(String, Vec<UserEventRecord>)> {
        self.records
            .borrow()
            .iter()
            .map(|(key, day)| (key.clone(), day.clone()))
            .collect()
    }

    /// Whether `date` has at least one record.
    pub fn has(&self, date: JalaliDate) -> bool {
        self.records
            .borrow()
            .get(&date_key(date))
            .is_some_and(|day| !day.is_empty())
    }

    /// Replace the records of `date`; empty records are dropped and an empty
    /// list removes the day. The change is persisted immediately.
    pub fn set(&self, date: JalaliDate, records: &[UserEventRecord]) {
        let cleaned: Vec<UserEventRecord> = records
            .iter()
            .filter(|record| !record.is_empty())
            .map(|record| UserEventRecord {
                title: record.title.trim().to_string(),
                time: record.time.trim().to_string(),
                at: record
                    .at
                    .as_deref()
                    .map(str::trim)
                    .filter(|at| !at.is_empty())
                    .map(str::to_string),
                notify_minutes: record.notify_minutes.filter(|minutes| *minutes >= 0),
            })
            .collect();
        let key = date_key(date);
        let changed = {
            let mut map = self.records.borrow_mut();
            if cleaned.is_empty() {
                map.remove(&key).is_some()
            } else if map.get(&key) == Some(&cleaned) {
                false
            } else {
                map.insert(key, cleaned);
                true
            }
        };
        if changed {
            self.save();
        }
    }

    /// Replace the whole in-memory map from the defaults domain (used after
    /// the verification run restores the user's saved values).
    pub fn reload(&self) {
        *self.records.borrow_mut() = Self::load().records.into_inner();
    }

    fn save(&self) {
        if !self.persist {
            return;
        }
        let records = self.records.borrow();
        let defaults = NSUserDefaults::standardUserDefaults();
        let key = NSString::from_str(USER_EVENTS_DEFAULTS_KEY);
        if records.is_empty() {
            defaults.removeObjectForKey(&key);
            return;
        }
        let title_key = NSString::from_str(RECORD_TITLE_KEY);
        let time_key = NSString::from_str(RECORD_TIME_KEY);
        let at_key = NSString::from_str(RECORD_AT_KEY);
        let notify_key = NSString::from_str(RECORD_NOTIFY_MINUTES_KEY);
        let keys: Vec<objc2::rc::Retained<NSString>> =
            records.keys().map(|key| NSString::from_str(key)).collect();
        // Each day is an array of {title, time, at?, notifyMinutes?} dictionaries.
        let values: Vec<objc2::rc::Retained<NSArray<NSDictionary<NSString, NSString>>>> = records
            .values()
            .map(|day| {
                let entries: Vec<objc2::rc::Retained<NSDictionary<NSString, NSString>>> = day
                    .iter()
                    .map(|record| {
                        let title = NSString::from_str(&record.title);
                        let time = NSString::from_str(&record.time);
                        let mut k: Vec<&NSString> = vec![&*title_key, &*time_key];
                        let mut v: Vec<objc2::rc::Retained<NSString>> = vec![title, time];
                        if let Some(at) = record.at.as_deref() {
                            k.push(&*at_key);
                            v.push(NSString::from_str(at));
                        }
                        if let Some(minutes) = record.notify_minutes {
                            k.push(&*notify_key);
                            v.push(NSString::from_str(&minutes.to_string()));
                        }
                        NSDictionary::from_retained_objects(&k, &v)
                    })
                    .collect();
                NSArray::from_retained_slice(&entries)
            })
            .collect();
        let key_refs: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
        let dictionary = NSDictionary::from_retained_objects(&key_refs, &values);
        // SAFETY: the dictionary only holds property-list values and is a
        // valid Objective-C object; it outlives this call.
        unsafe {
            defaults.setObject_forKey(Some(as_any_object(&*dictionary)), &key);
        }
    }
}

/// Coerce a reference to an Objective-C object into `&AnyObject`.
fn as_any_object<T: Message + ?Sized>(object: &T) -> &AnyObject {
    // SAFETY: every `T: Message` is an Objective-C object pointer at runtime,
    // and `AnyObject` is a repr(C) opaque wrapper of the same pointer.
    unsafe { &*(object as *const T as *const AnyObject) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(day: u8) -> JalaliDate {
        JalaliDate::new(1405, 9, day).unwrap()
    }

    fn record(title: &str, time: &str) -> UserEventRecord {
        UserEventRecord {
            title: title.to_string(),
            time: time.to_string(),
            at: None,
            notify_minutes: None,
        }
    }

    fn scheduled(title: &str, time: &str, at: &str) -> UserEventRecord {
        UserEventRecord {
            title: title.to_string(),
            time: time.to_string(),
            at: Some(at.to_string()),
            notify_minutes: None,
        }
    }

    #[test]
    fn records_are_stored_per_day_and_trimmed() {
        let events = UserEvents::in_memory();
        assert!(events.get(date(29)).is_empty());
        assert!(!events.has(date(29)));
        events.set(date(29), &[record("  سالگرد  ", "09:30")]);
        assert_eq!(events.get(date(29)), vec![record("سالگرد", "09:30")]);
        assert!(events.has(date(29)));
        assert!(events.get(date(30)).is_empty());
        // Editing replaces the records of that day only.
        events.set(date(29), &[record("سالگرد جدید", "10:00")]);
        assert_eq!(events.get(date(29)), vec![record("سالگرد جدید", "10:00")]);
        events.set(date(30), &[record("یلدا", "23:59")]);
        assert_eq!(events.get(date(30)), vec![record("یلدا", "23:59")]);
        // An empty list removes the records.
        events.set(date(29), &[]);
        assert!(events.get(date(29)).is_empty());
        events.set(date(30), &[]);
        assert!(events.get(date(30)).is_empty());
    }

    #[test]
    fn several_records_per_day_are_kept_in_order_with_their_times() {
        let events = UserEvents::in_memory();
        let records = vec![
            record("سالگرد ازدواج", "08:15"),
            record("قرار دکتر", "14:05"),
            record("   ", "16:00"),
            record("خرید هدیه", ""),
        ];
        events.set(date(29), &records);
        // Blank titles are dropped, the rest keeps its order and time.
        assert_eq!(
            events.get(date(29)),
            vec![
                record("سالگرد ازدواج", "08:15"),
                record("قرار دکتر", "14:05"),
                record("خرید هدیه", "")
            ]
        );
        assert!(events.has(date(29)));
    }

    #[test]
    fn old_stored_values_read_as_records_without_time() {
        // Oldest format: one multi-line string.
        assert_eq!(
            records_from_text("اول\nدوم\n\n"),
            vec![record("اول", ""), record("دوم", "")]
        );
        assert!(records_from_text("  \n ").is_empty());
        // Older array format: plain strings are handled by the same splitter.
        assert_eq!(records_from_text("سه"), vec![record("سه", "")]);
    }

    #[test]
    fn record_storage_keys_are_stable_and_distinct() {
        assert_eq!(date_key(date(1)), "1405-9-1");
        assert_eq!(date_key(date(29)), "1405-9-29");
        assert_ne!(date_key(date(1)), date_key(date(10)));
        assert_eq!(date_key(JalaliDate::new(1405, 1, 1).unwrap()), "1405-1-1");
    }

    #[test]
    fn event_times_are_optional_and_kept_per_record() {
        let events = UserEvents::in_memory();
        let records = vec![
            scheduled("سالگرد ازدواج", "09:30", "18:30"),
            record("قرار دکتر", "10:00"),
        ];
        events.set(date(29), &records);
        let stored = events.get(date(29));
        assert_eq!(stored[0].at.as_deref(), Some("18:30"));
        assert_eq!(stored[1].at, None);
        // An empty time is stored as no time.
        events.set(
            date(29),
            &[UserEventRecord {
                title: "بدون ساعت".to_string(),
                time: String::new(),
                at: Some("  ".to_string()),
                notify_minutes: None,
            }],
        );
        assert_eq!(events.get(date(29))[0].at, None);
        // all() exposes every day for the alarm check.
        assert_eq!(events.all().len(), 1);
        assert_eq!(events.all()[0].0, "1405-9-29");
    }

    #[test]
    fn long_titles_round_trip() {
        let events = UserEvents::in_memory();
        let long = "جشن شب یلدا، شب چلّهٔ ایرانیان با شعرخوانی و خوردن هندوانه و آجیل کنار خانواده";
        events.set(date(30), &[record(long, "21:30")]);
        assert_eq!(events.get(date(30)), vec![record(long, "21:30")]);
    }

    #[test]
    fn now_time_is_a_24_hour_clock() {
        let time = now_time();
        let (hour, minute) = time.split_once(':').unwrap();
        assert_eq!(hour.len(), 2);
        assert_eq!(minute.len(), 2);
        assert!(hour.parse::<u32>().unwrap() < 24);
        assert!(minute.parse::<u32>().unwrap() < 60);
        // The record constructor stamps it.
        let stamped = UserEventRecord::now("تست");
        assert_eq!(stamped.title, "تست");
        assert!(!stamped.time.is_empty());
    }
}
