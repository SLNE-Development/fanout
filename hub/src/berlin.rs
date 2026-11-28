//! Europe/Berlin local time without a time zone database: CET (UTC+1) with EU summer time (UTC+2) from the last
//! Sunday of March 01:00 UTC to the last Sunday of October 01:00 UTC. Planning features (series cadence, best
//! posting time, reminders) think in German local time.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, TimeZone, Utc, Weekday};

fn last_sunday(year: i32, month: u32) -> NaiveDate {
    let first_next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    }
    .expect("valid date");
    let last = first_next - Duration::days(1);
    last - Duration::days(i64::from(last.weekday().num_days_from_sunday()))
}

/// Whether summer time (CEST) applies at this instant.
pub fn is_summer_time(at: DateTime<Utc>) -> bool {
    let year = at.year();
    let start = Utc.from_utc_datetime(&last_sunday(year, 3).and_hms_opt(1, 0, 0).expect("valid time"));
    let end = Utc.from_utc_datetime(&last_sunday(year, 10).and_hms_opt(1, 0, 0).expect("valid time"));
    at >= start && at < end
}

pub fn offset(at: DateTime<Utc>) -> Duration {
    Duration::hours(if is_summer_time(at) { 2 } else { 1 })
}

/// Local wall-clock time in Berlin.
pub fn to_local(at: DateTime<Utc>) -> NaiveDateTime {
    at.naive_utc() + offset(at)
}

/// The instant of a Berlin wall-clock time. Ambiguous times (the repeated hour in October) resolve to the first
/// occurrence; times in the skipped hour in March are moved forward by one hour.
pub fn from_local(local: NaiveDateTime) -> DateTime<Utc> {
    let summer = Utc.from_utc_datetime(&(local - Duration::hours(2)));
    if is_summer_time(summer) {
        return summer;
    }
    Utc.from_utc_datetime(&(local - Duration::hours(1)))
}

pub fn today() -> NaiveDate {
    to_local(Utc::now()).date()
}

/// ISO weekday number, 1 = Monday … 7 = Sunday.
pub fn weekday_number(day: Weekday) -> u32 {
    day.number_from_monday()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn local(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn summer_and_winter() {
        assert_eq!(to_local(utc("2026-01-15T12:00:00Z")), local("2026-01-15 13:00"));
        assert_eq!(to_local(utc("2026-07-15T12:00:00Z")), local("2026-07-15 14:00"));
        // 2026: summer time from 29 March to 25 October.
        assert!(!is_summer_time(utc("2026-03-29T00:59:00Z")));
        assert!(is_summer_time(utc("2026-03-29T01:00:00Z")));
        assert!(is_summer_time(utc("2026-10-25T00:59:00Z")));
        assert!(!is_summer_time(utc("2026-10-25T01:00:00Z")));
    }

    #[test]
    fn local_round_trip() {
        assert_eq!(from_local(local("2026-07-15 18:00")), utc("2026-07-15T16:00:00Z"));
        assert_eq!(from_local(local("2026-12-01 18:00")), utc("2026-12-01T17:00:00Z"));
        assert_eq!(from_local(local("2026-10-25 02:30")), utc("2026-10-25T00:30:00Z"));
        assert_eq!(from_local(local("2026-10-25 03:30")), utc("2026-10-25T02:30:00Z"));
        assert_eq!(from_local(local("2026-03-29 02:30")), utc("2026-03-29T01:30:00Z"));
    }
}
