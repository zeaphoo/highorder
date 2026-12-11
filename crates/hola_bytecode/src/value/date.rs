//! Calendar dates and UTC instants (`docs/hola/types.md` §9.5).
//!
//! Both are stored as their canonical text, because that is also their JSON
//! form: a `date` is `YYYY-MM-DD` and a `datetime` is always UTC
//! `YYYY-MM-DDTHH:MM:SSZ`. The wrapper makes `is date`/`as date` distinguish
//! them from plain strings without inventing a second numbering scheme.

use std::fmt;

use crate::dismantle::{Dismantle, Handover};

/// A validated calendar date without a time zone.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DateValue {
    days: i64,
    text: String,
}

/// A validated UTC instant.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DateTimeValue {
    seconds: i64,
    text: String,
}

impl DateValue {
    pub fn parse(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
            return None;
        }
        let year = text[0..4].parse::<i64>().ok()?;
        let month = text[5..7].parse::<u32>().ok()?;
        let day = text[8..10].parse::<u32>().ok()?;
        if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
            return None;
        }
        Some(Self {
            days: days_from_civil(year, month, day),
            text: text.to_owned(),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn add_days(self, days: i64) -> Option<Self> {
        let total = self.days.checked_add(days)?;
        let (year, month, day) = civil_from_days(total);
        let text = format!("{year:04}-{month:02}-{day:02}");
        Some(Self { days: total, text })
    }

    pub fn days_since(&self, other: &Self) -> i64 {
        self.days - other.days
    }
}

impl DateTimeValue {
    pub fn parse(text: &str) -> Option<Self> {
        if !text.ends_with('Z') || text.len() != 20 || text.as_bytes()[10] != b'T' {
            return None;
        }
        let date = DateValue::parse(&text[..10])?;
        let hour = text[11..13].parse::<i64>().ok()?;
        let minute = text[14..16].parse::<i64>().ok()?;
        let second = text[17..19].parse::<i64>().ok()?;
        if text.as_bytes()[13] != b':' || text.as_bytes()[16] != b':' {
            return None;
        }
        if hour > 23 || minute > 59 || second > 59 {
            return None;
        }
        let seconds = date
            .days
            .checked_mul(86_400)?
            .checked_add(hour * 3_600 + minute * 60 + second)?;
        Some(Self {
            seconds,
            text: text.to_owned(),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn add_seconds(self, seconds: i64) -> Option<Self> {
        let total = self.seconds.checked_add(seconds)?;
        let days = total.div_euclid(86_400);
        let of_day = total.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);
        let hour = of_day / 3_600;
        let minute = (of_day % 3_600) / 60;
        let second = of_day % 60;
        let text = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z");
        Some(Self {
            seconds: total,
            text,
        })
    }

    pub fn seconds_since(&self, other: &Self) -> i64 {
        self.seconds - other.seconds
    }
}

impl fmt::Display for DateValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl fmt::Display for DateTimeValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl Dismantle for DateValue {
    fn dismantle(&mut self, _: &mut Handover<'_>) {}
}

impl Dismantle for DateTimeValue {
    fn dismantle(&mut self, _: &mut Handover<'_>) {}
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Howard Hinnant's civil-date algorithms: no table, no timezone database, and
/// valid for the proleptic Gregorian calendar the language documents.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month = i64::from(month);
    let day = i64::from(day);
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let days = days + 719_468;
    let era = if days >= 0 { days } else { days - 146_096 } / 146_097;
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    (year + i64::from(month <= 2), month as u32, day as u32)
}

/// Expand `yyyy`, `MM`, `dd`, `HH`, `mm`, `ss` in a format string.
pub fn format_temporal(text: &str, format: &str) -> String {
    let date = text.get(0..10).unwrap_or(text);
    let time = text.get(11..19).unwrap_or("00:00:00");
    format
        .replace("yyyy", &date[0..4])
        .replace("MM", &date[5..7])
        .replace("dd", &date[8..10])
        .replace("HH", &time[0..2])
        .replace("mm", &time[3..5])
        .replace("ss", &time[6..8])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_parse_and_round_trip() {
        let date = DateValue::parse("2024-02-29").unwrap();
        assert_eq!(date.to_string(), "2024-02-29");
        assert!(DateValue::parse("2023-02-29").is_none());
        assert!(DateValue::parse("2024-13-01").is_none());

        assert_eq!(date.clone().add_days(1).unwrap().to_string(), "2024-03-01");
        assert_eq!(date.clone().add_days(-1).unwrap().to_string(), "2024-02-28");
        assert_eq!(DateValue::parse("2024-03-01").unwrap().days_since(&date), 1);
    }

    #[test]
    fn datetimes_parse_and_arithmetic_crosses_days() {
        let instant = DateTimeValue::parse("2024-05-06T07:08:09Z").unwrap();
        assert_eq!(instant.to_string(), "2024-05-06T07:08:09Z");
        assert_eq!(
            instant.clone().add_seconds(1).unwrap().to_string(),
            "2024-05-06T07:08:10Z"
        );
        assert!(DateTimeValue::parse("2024-05-06T24:00:00Z").is_none());
        assert_eq!(
            DateTimeValue::parse("2024-05-07T07:08:09Z")
                .unwrap()
                .seconds_since(&instant),
            86_400
        );
    }
}
