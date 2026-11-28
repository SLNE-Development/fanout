//! German public holidays, computed (Easter by the anonymous Gregorian algorithm) – no external service.

use chrono::{Datelike, Duration, NaiveDate, Weekday};
use serde::Serialize;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Holiday {
    pub date: NaiveDate,
    pub name: &'static str,
    /// True for holidays in every state.
    pub nationwide: bool,
    /// State codes (ISO 3166-2:DE without the prefix) when not nationwide.
    pub states: Vec<&'static str>,
    /// Extra information, e.g. that a holiday only applies in parts of a state.
    pub note: Option<&'static str>,
}

/// Easter Sunday (Gregorian calendar).
pub fn easter(year: i32) -> NaiveDate {
    let a = year % 19;
    let b = year / 100;
    let c = year % 100;
    let d = b / 4;
    let e = b % 4;
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let i = c / 4;
    let k = c % 4;
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let month = (h + l - 7 * m + 114) / 31;
    let day = (h + l - 7 * m + 114) % 31 + 1;
    NaiveDate::from_ymd_opt(year, month as u32, day as u32).expect("valid easter date")
}

/// Buß- und Bettag: the Wednesday before 23 November.
fn repentance_day(year: i32) -> NaiveDate {
    let mut d = NaiveDate::from_ymd_opt(year, 11, 22).expect("valid date");
    while d.weekday() != Weekday::Wed {
        d -= Duration::days(1);
    }
    d
}

/// All public holidays of one year, sorted by date.
pub fn for_year(year: i32) -> Vec<Holiday> {
    let fixed = |m: u32, d: u32| NaiveDate::from_ymd_opt(year, m, d).expect("valid date");
    let e = easter(year);
    let all = |date, name| Holiday { date, name, nationwide: true, states: vec![], note: None };
    let some = |date, name, states: &[&'static str], note| Holiday { date, name, nationwide: false, states: states.to_vec(), note };
    let mut days = vec![
        all(fixed(1, 1), "Neujahr"),
        some(fixed(1, 6), "Heilige Drei Könige", &["BW", "BY", "ST"], None),
        all(e - Duration::days(2), "Karfreitag"),
        some(e, "Ostersonntag", &["BB"], None),
        all(e + Duration::days(1), "Ostermontag"),
        all(fixed(5, 1), "Tag der Arbeit"),
        all(e + Duration::days(39), "Christi Himmelfahrt"),
        some(e + Duration::days(49), "Pfingstsonntag", &["BB"], None),
        all(e + Duration::days(50), "Pfingstmontag"),
        some(e + Duration::days(60), "Fronleichnam", &["BW", "BY", "HE", "NW", "RP", "SL"], Some("Auch in Teilen von Sachsen und Thüringen")),
        some(fixed(8, 15), "Mariä Himmelfahrt", &["SL"], Some("Auch in Gemeinden Bayerns mit überwiegend katholischer Bevölkerung")),
        all(fixed(10, 3), "Tag der Deutschen Einheit"),
        some(fixed(10, 31), "Reformationstag", &["BB", "HB", "HH", "MV", "NI", "SN", "ST", "SH", "TH"], None),
        some(fixed(11, 1), "Allerheiligen", &["BW", "BY", "NW", "RP", "SL"], None),
        some(repentance_day(year), "Buß- und Bettag", &["SN"], None),
        all(fixed(12, 25), "1. Weihnachtsfeiertag"),
        all(fixed(12, 26), "2. Weihnachtsfeiertag"),
    ];
    if year >= 2019 {
        let states: &[&'static str] = if year >= 2023 { &["BE", "MV"] } else { &["BE"] };
        days.push(some(fixed(3, 8), "Internationaler Frauentag", states, None));
    }
    if year >= 2019 {
        days.push(some(fixed(9, 20), "Weltkindertag", &["TH"], None));
    }
    if year == 2025 {
        days.push(some(fixed(5, 8), "Tag der Befreiung", &["BE"], Some("Einmaliger Feiertag 2025")));
    }
    days.push(some(fixed(8, 8), "Augsburger Friedensfest", &["BY"], Some("Nur im Stadtgebiet Augsburg")));
    days.sort_by_key(|h| h.date);
    days
}

/// Holidays between `from` and `to` (inclusive).
pub fn between(from: NaiveDate, to: NaiveDate) -> Vec<Holiday> {
    (from.year()..=to.year()).flat_map(for_year).filter(|h| h.date >= from && h.date <= to).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn easter_dates() {
        assert_eq!(easter(2024), d("2024-03-31"));
        assert_eq!(easter(2025), d("2025-04-20"));
        assert_eq!(easter(2026), d("2026-04-05"));
        assert_eq!(easter(2027), d("2027-03-28"));
        assert_eq!(easter(2038), d("2038-04-25"));
    }

    #[test]
    fn movable_holidays_2026() {
        let days = for_year(2026);
        let find = |name: &str| days.iter().find(|h| h.name == name).unwrap().date;
        assert_eq!(find("Karfreitag"), d("2026-04-03"));
        assert_eq!(find("Christi Himmelfahrt"), d("2026-05-14"));
        assert_eq!(find("Pfingstmontag"), d("2026-05-25"));
        assert_eq!(find("Fronleichnam"), d("2026-06-04"));
        assert_eq!(find("Buß- und Bettag"), d("2026-11-18"));
        assert_eq!(days.iter().filter(|h| h.nationwide).count(), 9);
    }

    #[test]
    fn range_spans_years() {
        let days = between(d("2026-12-24"), d("2027-01-06"));
        let names: Vec<&str> = days.iter().map(|h| h.name).collect();
        assert_eq!(names, ["1. Weihnachtsfeiertag", "2. Weihnachtsfeiertag", "Neujahr", "Heilige Drei Könige"]);
    }
}
