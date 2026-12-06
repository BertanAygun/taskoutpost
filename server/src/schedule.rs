use chrono::{DateTime, Datelike, Days, LocalResult, Months, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

/// Largest supported calendar year, so dates stay in `YYYY-MM-DD` form.
const MAX_YEAR: i32 = 9999;
pub const MAX_INTERVAL: u32 = 1000;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, sqlx::Type, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Mode {
    Once,
    Fixed,
    AfterCompletion,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, sqlx::Type, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
#[sqlx(rename_all = "lowercase")]
pub enum Unit {
    Day,
    Week,
    Month,
    Year,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Interval {
    pub count: u32,
    pub unit: Unit,
}

impl Interval {
    pub fn is_valid(self) -> bool {
        (1..=MAX_INTERVAL).contains(&self.count)
    }

    /// Adds `times` intervals to `date`. Month and year steps clamp to the last
    /// day of a shorter month. Returns `None` when the result is out of range.
    pub fn add(self, date: NaiveDate, times: u32) -> Option<NaiveDate> {
        let steps = self.count.checked_mul(times)?;
        let result = match self.unit {
            Unit::Day => date.checked_add_days(Days::new(u64::from(steps))),
            Unit::Week => date.checked_add_days(Days::new(u64::from(steps.checked_mul(7)?))),
            Unit::Month => date.checked_add_months(Months::new(steps)),
            Unit::Year => date.checked_add_months(Months::new(steps.checked_mul(12)?)),
        }?;
        (result.year() <= MAX_YEAR).then_some(result)
    }
}

/// Recurrence as exposed by the API; `once` schedules have no recurrence.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Recurrence {
    pub mode: RecurringMode,
    pub interval: Interval,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecurringMode {
    Fixed,
    AfterCompletion,
}

impl From<RecurringMode> for Mode {
    fn from(mode: RecurringMode) -> Self {
        match mode {
            RecurringMode::Fixed => Mode::Fixed,
            RecurringMode::AfterCompletion => Mode::AfterCompletion,
        }
    }
}

impl Recurrence {
    pub fn from_parts(mode: Mode, count: Option<i64>, unit: Option<Unit>) -> Option<Self> {
        let mode = match mode {
            Mode::Once => return None,
            Mode::Fixed => RecurringMode::Fixed,
            Mode::AfterCompletion => RecurringMode::AfterCompletion,
        };
        Some(Self {
            mode,
            interval: Interval {
                count: u32::try_from(count?).ok()?,
                unit: unit?,
            },
        })
    }
}

pub fn parse_timezone(value: &str) -> Option<Tz> {
    value.parse().ok()
}

pub fn parse_date(value: &str) -> Option<NaiveDate> {
    if value.len() != 10 {
        return None;
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .ok()
        .filter(|date| (1..=MAX_YEAR).contains(&date.year()))
}

pub fn format_date(date: NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

pub fn local_date(now: DateTime<Utc>, timezone: Tz) -> NaiveDate {
    now.with_timezone(&timezone).date_naive()
}

/// First instant of `date` in `timezone`. A skipped midnight resolves to the
/// first valid local time; a repeated midnight resolves to the earlier instant.
pub fn start_of_day(date: NaiveDate, timezone: Tz) -> Option<DateTime<Utc>> {
    let midnight = date.and_hms_opt(0, 0, 0)?;
    for minute in 0..(26 * 60) {
        let local = midnight.checked_add_signed(chrono::Duration::minutes(minute))?;
        match timezone.from_local_datetime(&local) {
            LocalResult::Single(instant) => return Some(instant.with_timezone(&Utc)),
            LocalResult::Ambiguous(earlier, _) => return Some(earlier.with_timezone(&Utc)),
            LocalResult::None => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(value: &str) -> NaiveDate {
        parse_date(value).expect("valid date")
    }

    fn every(count: u32, unit: Unit) -> Interval {
        Interval { count, unit }
    }

    #[test]
    fn fixed_month_steps_clamp_without_drifting_from_the_anchor() {
        let monthly = every(1, Unit::Month);
        let anchor = date("2027-01-31");
        assert_eq!(monthly.add(anchor, 1), Some(date("2027-02-28")));
        assert_eq!(monthly.add(anchor, 2), Some(date("2027-03-31")));
        assert_eq!(monthly.add(date("2028-01-31"), 1), Some(date("2028-02-29")));
        assert_eq!(
            every(3, Unit::Month).add(anchor, 1),
            Some(date("2027-04-30"))
        );
    }

    #[test]
    fn leap_day_yearly_clamps_in_common_years_and_returns_in_leap_years() {
        let yearly = every(1, Unit::Year);
        let anchor = date("2028-02-29");
        assert_eq!(yearly.add(anchor, 1), Some(date("2029-02-28")));
        assert_eq!(yearly.add(anchor, 4), Some(date("2032-02-29")));
    }

    #[test]
    fn day_and_week_steps_are_calendar_days() {
        assert_eq!(
            every(3, Unit::Day).add(date("2027-12-30"), 1),
            Some(date("2028-01-02"))
        );
        assert_eq!(
            every(2, Unit::Week).add(date("2027-02-20"), 2),
            Some(date("2027-03-20"))
        );
    }

    #[test]
    fn overflow_and_out_of_range_years_return_none() {
        assert_eq!(every(1000, Unit::Year).add(date("9000-01-01"), 1), None);
        assert_eq!(
            every(1000, Unit::Year).add(date("2027-01-01"), u32::MAX),
            None
        );
        assert_eq!(every(1, Unit::Day).add(date("9999-12-31"), 1), None);
        assert!(!every(0, Unit::Day).is_valid());
        assert!(!every(1001, Unit::Day).is_valid());
        assert!(every(1000, Unit::Day).is_valid());
    }

    #[test]
    fn dates_must_be_strict_iso_calendar_dates() {
        assert!(parse_date("2027-02-29").is_none());
        assert!(parse_date("2027-2-1").is_none());
        assert!(parse_date("+2027-02-01").is_none());
        assert!(parse_date("2028-02-29").is_some());
    }

    #[test]
    fn start_of_day_handles_skipped_and_repeated_midnights() {
        // Santiago skipped 00:00-00:59 on 2022-09-11 (UTC-4 to UTC-3).
        let santiago = parse_timezone("America/Santiago").expect("zone");
        assert_eq!(
            start_of_day(date("2022-09-11"), santiago),
            Some("2022-09-11T04:00:00Z".parse().expect("instant"))
        );
        // Santiago repeated 23:00-23:59 on 2022-04-02, so midnight is unique;
        // Havana repeats midnight on 2022-11-06 (UTC-4 to UTC-5).
        let havana = parse_timezone("America/Havana").expect("zone");
        assert_eq!(
            start_of_day(date("2022-11-06"), havana),
            Some("2022-11-06T04:00:00Z".parse().expect("instant"))
        );
        let utc = parse_timezone("UTC").expect("zone");
        assert_eq!(
            start_of_day(date("2027-03-01"), utc),
            Some("2027-03-01T00:00:00Z".parse().expect("instant"))
        );
    }

    #[test]
    fn local_date_uses_the_given_timezone_not_utc() {
        let instant: DateTime<Utc> = "2027-03-01T03:00:00Z".parse().expect("instant");
        let new_york = parse_timezone("America/New_York").expect("zone");
        assert_eq!(local_date(instant, new_york), date("2027-02-28"));
        assert!(parse_timezone("Mars/Base").is_none());
    }
}
