use chrono::{DateTime, Local, NaiveDate, TimeZone};

fn parse(stamp: &str) -> Option<DateTime<Local>> {
    if let Ok(t) = DateTime::parse_from_rfc3339(stamp) {
        return Some(t.with_timezone(&Local));
    }
    let date = NaiveDate::parse_from_str(stamp.get(..10)?, "%Y-%m-%d").ok()?;
    Local.from_local_datetime(&date.and_hms_opt(0, 0, 0)?).earliest()
}

pub fn ago(stamp: &str) -> String {
    match parse(stamp) {
        Some(then) => since(then, now()),
        None => stamp.to_string(),
    }
}

/// A moment in Unix seconds as the others here are given.
pub fn stamp(at: i64) -> String {
    DateTime::from_timestamp(at, 0).map(|then| then.to_rfc3339()).unwrap_or_default()
}

/// How long ago a moment in Unix seconds is.
pub fn ago_secs(at: u64) -> String {
    let then = i64::try_from(at).ok().and_then(|at| DateTime::from_timestamp(at, 0));
    then.map_or_else(|| "some time ago".into(), |then| since(then.with_timezone(&Local), now()))
}

/// The age alone, as short as the column of the list it stands in.
pub fn short(stamp: &str) -> String {
    let said = ago(stamp);
    match said.split_once(", ") {
        Some((day, year)) if year.len() == 4 => {
            format!("{} \u{2019}{}", day.split(' ').next().unwrap_or(day), &year[2..])
        }
        _ => said.trim_end_matches(" ago").replace("just now", "now"),
    }
}

pub(crate) fn now() -> DateTime<Local> {
    #[cfg(test)]
    if let Some(at) = tests::HELD.get() {
        return at;
    }
    static HELD: std::sync::OnceLock<Option<DateTime<Local>>> = std::sync::OnceLock::new();
    HELD.get_or_init(|| std::env::var("MURDOCK_NOW").ok().and_then(|v| parse(&v))).unwrap_or_else(Local::now)
}

pub fn exact(stamp: &str) -> String {
    match parse(stamp) {
        Some(then) => then.format("%b %-d %Y, %H:%M").to_string(),
        None => stamp.to_string(),
    }
}

/// The day as a sentence ends in it: "today", "Monday", "Dec 18", "in 2024".
pub fn on(stamp: &str) -> String {
    parse(stamp).map_or_else(|| stamp.to_string(), |then| on_day(then, now()))
}

fn on_day(then: DateTime<Local>, now: DateTime<Local>) -> String {
    use chrono::Datelike as _;
    match (now.date_naive() - then.date_naive()).num_days() {
        ..=0 => "today".into(),
        1 => "yesterday".into(),
        2..=6 => then.format("%A").to_string(),
        _ if then.year() == now.year() => then.format("%b %-d").to_string(),
        _ => then.format("in %Y").to_string(),
    }
}

/// The day alone.
pub fn day(stamp: &str) -> String {
    match parse(stamp) {
        Some(then) => then.format("%b %-d %Y").to_string(),
        None => stamp.to_string(),
    }
}

fn since(then: DateTime<Local>, now: DateTime<Local>) -> String {
    let secs = (now - then).num_seconds();
    if secs < 60 {
        return "just now".into();
    }
    let mins = secs / 60;
    if mins < 60 {
        return format!("{mins}m ago");
    }
    let hours = mins / 60;
    if hours < 24 {
        return format!("{hours}h ago");
    }
    let days = hours / 24;
    if days < 7 {
        return format!("{days}d ago");
    }
    match then.format("%Y").to_string() == now.format("%Y").to_string() {
        true => then.format("%b %-d").to_string(),
        false => then.format("%b %-d, %Y").to_string(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use chrono::Duration;

    use super::*;

    thread_local! {
        pub(super) static HELD: std::cell::Cell<Option<DateTime<Local>>> = const { std::cell::Cell::new(None) };
    }

    /// The rest of this test is on this day, whatever day it runs on.
    pub(crate) fn hold(stamp: &str) {
        HELD.set(Some(parse(stamp).unwrap()));
    }

    pub(crate) fn now() -> DateTime<Local> {
        parse("2026-09-02T12:00:00+00:00").unwrap()
    }

    #[test]
    fn a_stamp_is_read_at_the_coarsest_unit_that_still_says_something() {
        let ago = |d: Duration| since(now() - d, now());
        assert_eq!(ago(Duration::seconds(9)), "just now");
        assert_eq!(ago(Duration::minutes(1)), "1m ago");
        assert_eq!(ago(Duration::minutes(59)), "59m ago");
        assert_eq!(ago(Duration::hours(5)), "5h ago");
        assert_eq!(ago(Duration::hours(47)), "1d ago");
        assert_eq!(ago(Duration::days(6)), "6d ago");
        assert_eq!(ago(Duration::days(9)), "Aug 24");
        assert_eq!(ago(Duration::days(400)), "Jul 29, 2025");
        assert_eq!(since(now() + Duration::seconds(30), now()), "just now");
    }

    #[test]
    fn a_day_is_named_as_people_say_it() {
        let on = |days: i64| on_day(now() - Duration::days(days), now());
        let said = [on(-1), on(0), on(1), on(2), on(6), on(7), on(400)];
        assert_eq!(said, ["today", "today", "yesterday", "Monday", "Thursday", "Aug 26", "in 2025"]);
    }

    #[test]
    fn both_stamp_shapes_parse_and_an_unknown_one_is_shown_as_it_came() {
        assert!(parse("2026-08-31T14:22:05.123+00:00").is_some(), "what Bitbucket returns");
        assert!(parse("2026-08-31").is_some(), "and a bare date");
        assert_eq!(ago("last tuesday"), "last tuesday");
        assert_eq!(exact("last tuesday"), "last tuesday");
    }
}
