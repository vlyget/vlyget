//! Moments as `2027-01-31T12:00:00Z` and days as `2027-01-31`, always in UTC.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

pub const DAY: i64 = 24 * 60 * 60;

/// Seconds since 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Time(pub i64);

impl Time {
    pub fn now() -> Self {
        Self(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64))
    }

    pub fn day(self) -> Day {
        Day(self.0.div_euclid(DAY))
    }
}

/// Days since 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day(i64);

// Howard Hinnant's algorithms: https://howardhinnant.github.io/date_algorithms.html
fn to_civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, doy - (153 * mp + 2) / 5 + 1)
}

fn from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

impl fmt::Display for Day {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = to_civil(self.0);
        write!(f, "{year:04}-{month:02}-{day:02}")
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let second = self.0.rem_euclid(DAY);
        write!(f, "{}T{:02}:{:02}:{:02}Z", self.day(), second / 3600, second / 60 % 60, second % 60)
    }
}

/// Reads the numbers of `text`, which has to look exactly like `shape` with a digit for each 0.
fn numbers(text: &str, shape: &str) -> Option<Vec<i64>> {
    let fits = text.len() == shape.len()
        && text.bytes().zip(shape.bytes()).all(|(t, s)| if s == b'0' { t.is_ascii_digit() } else { t == s });
    fits.then(|| {
        let parts = text.split(|c: char| !c.is_ascii_digit()).filter(|part| !part.is_empty());
        parts.filter_map(|part| part.parse().ok()).collect()
    })
}

impl FromStr for Day {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let day = numbers(text, "0000-00-00").map(|n| Self(from_civil(n[0], n[1], n[2])));
        // Written out again it's something else if it doesn't exist, such as 30 February.
        day.filter(|day| day.to_string() == text).ok_or_else(|| format!("{text:?} isn't a date such as 2027-01-31"))
    }
}

impl FromStr for Time {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let time = numbers(text, "0000-00-00T00:00:00Z")
            .map(|n| Self(from_civil(n[0], n[1], n[2]) * DAY + n[3] * 3600 + n[4] * 60 + n[5]));
        time.filter(|time| time.to_string() == text)
            .ok_or_else(|| format!("{text:?} isn't a time such as 2027-01-31T12:00:00Z"))
    }
}

macro_rules! as_text {
    ($type:ty) => {
        impl Serialize for $type {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }
        impl<'de> Deserialize<'de> for $type {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                String::deserialize(deserializer)?.parse().map_err(serde::de::Error::custom)
            }
        }
    };
}
as_text!(Day);
as_text!(Time);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes() {
        assert_eq!(Time(0).to_string(), "1970-01-01T00:00:00Z");
        assert_eq!("2027-01-31T12:30:05Z".parse::<Time>().unwrap().0, 1_801_398_605);
        assert_eq!("2028-02-29".parse::<Day>().unwrap().to_string(), "2028-02-29");
        for odd in ["", "2027-02-29", "2027-13-01", "2027-1-1", "2027-00-10", "2027-01-31T00:00:00Z"] {
            assert!(odd.parse::<Day>().is_err(), "{odd}");
        }
        for odd in ["2027-01-31", "2027-01-31T25:00:00Z", "2027-01-31T12:00:00+01:00", "2027-01-31T12:00:60Z"] {
            assert!(odd.parse::<Time>().is_err(), "{odd}");
        }
    }
}
