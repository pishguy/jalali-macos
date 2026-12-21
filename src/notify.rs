//! How long before an event its alarm is shown.
//!
//! The lead time is configured on the notifications tab of the settings page
//! as a number of days, hours and minutes and stored in `NSUserDefaults`, so
//! it survives relaunches. It only applies to events that have a clock time.

use objc2_foundation::{NSString, NSUserDefaults};

use crate::calendar::persian_num;

/// `NSUserDefaults` key holding the lead time in minutes.
pub const NOTIFY_TOTAL_KEY: &str = "CalendarNotifyMinutes";

/// Units a lead-time row can be set to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotifyUnit {
    Days,
    Hours,
    Minutes,
}

impl NotifyUnit {
    pub const ALL: [NotifyUnit; 3] = [NotifyUnit::Days, NotifyUnit::Hours, NotifyUnit::Minutes];

    /// Persian name of the unit.
    pub fn label(self) -> &'static str {
        match self {
            NotifyUnit::Days => "روز",
            NotifyUnit::Hours => "ساعت",
            NotifyUnit::Minutes => "دقیقه",
        }
    }

    /// Largest value the unit accepts.
    pub fn max(self) -> u32 {
        match self {
            NotifyUnit::Days => 30,
            NotifyUnit::Hours => 23,
            NotifyUnit::Minutes => 59,
        }
    }

    pub fn minutes(self) -> i64 {
        match self {
            NotifyUnit::Days => 24 * 60,
            NotifyUnit::Hours => 60,
            NotifyUnit::Minutes => 1,
        }
    }
}

/// Lead time before an event, split in the three parts the settings page
/// edits (one unit per row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotifySettings {
    pub rows: [(NotifyUnit, u32); 3],
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self {
            rows: [
                (NotifyUnit::Days, 0),
                (NotifyUnit::Hours, 1),
                (NotifyUnit::Minutes, 0),
            ],
        }
    }
}

impl NotifySettings {
    /// Read the saved lead time (a missing key means the default).
    /// The total is split back into the canonical روز / ساعت / دقیقه rows.
    pub fn load() -> Self {
        let defaults = NSUserDefaults::standardUserDefaults();
        let key = NSString::from_str(NOTIFY_TOTAL_KEY);
        match defaults.objectForKey(&key) {
            Some(_) => Self::from_total_minutes(defaults.integerForKey(&key).max(0) as i64),
            None => Self::default(),
        }
    }

    /// Persist the lead time as one total in minutes.
    pub fn save(&self) {
        let defaults = NSUserDefaults::standardUserDefaults();
        defaults.setInteger_forKey(
            self.total_minutes() as isize,
            &NSString::from_str(NOTIFY_TOTAL_KEY),
        );
    }

    /// Split `total` minutes into the canonical day / hour / minute rows
    /// (clamped to what the three row limits can hold).
    pub fn from_total_minutes(total: i64) -> Self {
        let total = total.clamp(0, 30 * 1440 + 23 * 60 + 59);
        let days = (total / (24 * 60)) as u32;
        let rest = total - i64::from(days) * 24 * 60;
        let hours = (rest / 60) as u32;
        let minutes = (rest % 60) as u32;
        Self {
            rows: [
                (NotifyUnit::Days, days),
                (NotifyUnit::Hours, hours),
                (NotifyUnit::Minutes, minutes),
            ],
        }
    }

    /// Total lead time in minutes.
    pub fn total_minutes(&self) -> i64 {
        self.rows
            .iter()
            .map(|(unit, value)| unit.minutes() * i64::from(*value))
            .sum()
    }

    /// Persian summary such as `۱ ساعت و ۳۰ دقیقه قبل از رویداد`, or
    /// `در ساعت رویداد` when the lead time is zero.
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (unit, value) in self.rows {
            if value == 0 {
                continue;
            }
            parts.push(format!("{} {}", persian_num(value as i32), unit.label()));
        }
        if parts.is_empty() {
            "در ساعت رویداد".to_string()
        } else {
            format!("{} قبل از رویداد", parts.join(" و "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn total_minutes_adds_the_three_rows() {
        let settings = NotifySettings {
            rows: [
                (NotifyUnit::Days, 1),
                (NotifyUnit::Hours, 2),
                (NotifyUnit::Minutes, 30),
            ],
        };
        assert_eq!(settings.total_minutes(), 24 * 60 + 2 * 60 + 30);
        let settings = NotifySettings {
            rows: [
                (NotifyUnit::Minutes, 13),
                (NotifyUnit::Hours, 45),
                (NotifyUnit::Days, 0),
            ],
        };
        assert_eq!(settings.total_minutes(), 13 + 45 * 60);
        assert_eq!(NotifySettings::default().total_minutes(), 60);
    }

    #[test]
    fn summary_lists_non_zero_units_in_persian() {
        let settings = NotifySettings {
            rows: [
                (NotifyUnit::Days, 1),
                (NotifyUnit::Hours, 1),
                (NotifyUnit::Minutes, 30),
            ],
        };
        assert_eq!(settings.summary(), "۱ روز و ۱ ساعت و ۳۰ دقیقه قبل از رویداد");
        let settings = NotifySettings {
            rows: [
                (NotifyUnit::Days, 0),
                (NotifyUnit::Hours, 0),
                (NotifyUnit::Minutes, 0),
            ],
        };
        assert_eq!(settings.summary(), "در ساعت رویداد");
    }

    #[test]
    fn totals_split_back_into_canonical_rows() {
        let settings = NotifySettings::from_total_minutes(13 * 60 + 45);
        assert_eq!(
            settings.rows,
            [
                (NotifyUnit::Days, 0),
                (NotifyUnit::Hours, 13),
                (NotifyUnit::Minutes, 45)
            ]
        );
        let settings = NotifySettings::from_total_minutes(1440 + 90);
        assert_eq!(
            settings.rows,
            [
                (NotifyUnit::Days, 1),
                (NotifyUnit::Hours, 1),
                (NotifyUnit::Minutes, 30)
            ]
        );
        assert_eq!(NotifySettings::from_total_minutes(0).total_minutes(), 0);
        assert_eq!(
            NotifySettings::from_total_minutes(-5).total_minutes(),
            0
        );
        // A round trip keeps the total.
        let original = NotifySettings {
            rows: [
                (NotifyUnit::Minutes, 59),
                (NotifyUnit::Hours, 23),
                (NotifyUnit::Days, 30),
            ],
        };
        let split = NotifySettings::from_total_minutes(original.total_minutes());
        assert_eq!(split.total_minutes(), original.total_minutes());
    }

    #[test]
    fn units_have_labels_limits_and_minutes() {
        assert_eq!(NotifyUnit::Days.label(), "روز");
        assert_eq!(NotifyUnit::Hours.label(), "ساعت");
        assert_eq!(NotifyUnit::Minutes.label(), "دقیقه");
        assert_eq!(NotifyUnit::Days.max(), 30);
        assert_eq!(NotifyUnit::Hours.max(), 23);
        assert_eq!(NotifyUnit::Minutes.max(), 59);
        assert_eq!(NotifyUnit::Days.minutes(), 1440);
        assert_eq!(NotifyUnit::Hours.minutes(), 60);
        assert_eq!(NotifyUnit::Minutes.minutes(), 1);
        assert_eq!(NotifyUnit::ALL.len(), 3);
    }
}
