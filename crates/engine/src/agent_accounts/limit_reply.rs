//! A provider's own "out of usage" reply, read for rotation: which window ran
//! out and when it resets.
//!
//! A limit reply is the provider's word on an account and always beats the
//! usage numbers (a probe can be hours stale, or rate-limited itself): the
//! account counts as full for that window until the reset the reply names
//! (see [`super::AgentAccounts::note_run_limited`]). The texts read here are
//! the Claude CLI's ("You've hit your 5-hour limit · resets 5am (UTC)",
//! "You've hit your weekly limit · resets Dec 8, 6pm (America/New_York)")
//! and the harness's own ("Claude weekly limit reached — the turn was
//! blocked. It resets Dec 5, 8:00am (UTC).").

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use regex::Regex;
use std::sync::LazyLock;

/// The usage window a limit reply names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LimitWindow {
    /// The rolling 5-hour (session) window.
    FiveHour,
    /// A weekly window (all models, or one model family's).
    Week,
    /// Anything else: a model's own limit, a bare 429, "usage limit".
    Other,
}

impl LimitWindow {
    /// The usage window label the accounts page shows for it.
    pub(crate) fn label(self) -> Option<&'static str> {
        match self {
            LimitWindow::FiveHour => Some("Session"),
            LimitWindow::Week => Some("Week"),
            LimitWindow::Other => None,
        }
    }
}

/// What a limit reply says.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LimitReply {
    pub window: LimitWindow,
    /// When it resets, when the reply said (already in the future).
    pub resets_at: Option<DateTime<Utc>>,
}

static WINDOW_FIVE_HOUR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(5-hour|five[- ]hour|session)\b").unwrap());
static WINDOW_WEEK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(weekly|week|7-day|seven[- ]day)\b").unwrap());
/// "resets Dec 8, 6pm (America/New_York)", "resets 5am (UTC)",
/// "resets Dec 5, 8:00am (UTC)".
static RESETS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)resets\s+(?:(?P<mon>jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s+(?P<day>\d{1,2}),?\s+)?(?:at\s+)?(?P<hour>\d{1,2})(?::(?P<min>\d{2}))?\s*(?P<ampm>am|pm)?\s*(?:\((?P<tz>[A-Za-z_/+\-0-9]+)\))?",
    )
    .unwrap()
});

/// Reads a limit reply's window and reset. `None` when `message` isn't a
/// limit reply at all.
pub(crate) fn parse(message: &str, now: DateTime<Utc>) -> Option<LimitReply> {
    use zeron_proto::run_errors::{ProviderProblem, provider_problem};
    if provider_problem(message) != Some(ProviderProblem::LimitReached) {
        return None;
    }
    let window = if WINDOW_FIVE_HOUR.is_match(message) {
        LimitWindow::FiveHour
    } else if WINDOW_WEEK.is_match(message) {
        LimitWindow::Week
    } else {
        LimitWindow::Other
    };
    Some(LimitReply {
        window,
        resets_at: reset_time(message, now),
    })
}

/// Whether a provider reply's unified rate-limit headers say the account has
/// room (`allowed`, `allowed_warning`).
pub(crate) fn allowed(headers: &reqwest::header::HeaderMap) -> bool {
    headers
        .get("anthropic-ratelimit-unified-status")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| matches!(v.trim(), "allowed" | "allowed_warning"))
}

/// What a provider reply's unified rate-limit headers say: `Some` when the
/// account is out of usage (`anthropic-ratelimit-unified-status: rejected`),
/// with the window that ran out and its reset; `None` when it has room or
/// the headers say nothing.
pub(crate) fn from_headers(headers: &reqwest::header::HeaderMap, now: DateTime<Utc>) -> Option<LimitReply> {
    let get = |name: &str| {
        headers
            .get(format!("anthropic-ratelimit-unified-{name}"))
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    if get("status")?.trim() != "rejected" {
        return None;
    }
    let full = |window: &str| {
        get(&format!("{window}-utilization"))
            .and_then(|v| v.trim().parse::<f64>().ok())
            .is_some_and(|used| used >= 1.0)
    };
    let reset = |name: &str| {
        get(name)
            .and_then(|v| v.trim().parse::<i64>().ok())
            .and_then(|at| DateTime::from_timestamp(at, 0))
            .filter(|at| *at > now)
    };
    Some(if full("7d") {
        LimitReply { window: LimitWindow::Week, resets_at: reset("7d-reset") }
    } else if full("5h") {
        LimitReply { window: LimitWindow::FiveHour, resets_at: reset("5h-reset") }
    } else {
        LimitReply { window: LimitWindow::Other, resets_at: reset("reset") }
    })
}

fn reset_time(message: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let caps = RESETS.captures(message)?;
    let mut hour: u32 = caps.name("hour")?.as_str().parse().ok()?;
    let minute: u32 = caps
        .name("min")
        .map_or(Some(0), |m| m.as_str().parse().ok())?;
    match caps.name("ampm").map(|m| m.as_str().to_ascii_lowercase()) {
        Some(ampm) if hour == 12 => hour = if ampm == "am" { 0 } else { 12 },
        Some(ampm) if ampm == "pm" => hour += 12,
        Some(_) => {}
        // A bare "resets 17" isn't a time this reads.
        None if caps.name("min").is_none() => return None,
        None => {}
    }
    let time = NaiveTime::from_hms_opt(hour, minute, 0)?;
    let tz: chrono_tz::Tz = match caps.name("tz").map(|m| m.as_str()) {
        None => chrono_tz::UTC,
        Some(name) if name.eq_ignore_ascii_case("utc") || name.eq_ignore_ascii_case("gmt") => {
            chrono_tz::UTC
        }
        Some(name) => name.parse().ok()?,
    };
    let local_now = now.with_timezone(&tz);
    let at = match (caps.name("mon"), caps.name("day")) {
        (Some(mon), Some(day)) => {
            let month = month_number(mon.as_str())?;
            let day: u32 = day.as_str().parse().ok()?;
            // A date without a year: this year's, or next year's when that
            // is long past (a reset in early January read in late December).
            let mut date = NaiveDate::from_ymd_opt(local_now.year(), month, day)?;
            if date < local_now.date_naive() - Duration::days(180) {
                date = NaiveDate::from_ymd_opt(local_now.year() + 1, month, day)?;
            }
            tz.from_local_datetime(&date.and_time(time)).earliest()?
        }
        _ => {
            // A time alone: its next occurrence.
            let today = tz
                .from_local_datetime(&local_now.date_naive().and_time(time))
                .earliest()?;
            if today > local_now {
                today
            } else {
                today + Duration::days(1)
            }
        }
    };
    let at = at.with_timezone(&Utc);
    (at > now).then_some(at)
}

fn month_number(name: &str) -> Option<u32> {
    let names = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let lower = name.to_ascii_lowercase();
    names
        .iter()
        .position(|n| lower.starts_with(n))
        .map(|i| i as u32 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn the_clis_five_hour_reply_resets_at_its_next_time() {
        let now = at("2026-12-06T04:21:00Z");
        let reply = parse("You've hit your 5-hour limit · resets 5am (UTC)", now).unwrap();
        assert_eq!(reply.window, LimitWindow::FiveHour);
        assert_eq!(reply.resets_at, Some(at("2026-12-06T05:00:00Z")));
        // Past today's 5am: tomorrow's.
        let late = at("2026-12-06T06:00:00Z");
        let reply = parse("You've hit your 5-hour limit · resets 5am (UTC)", late).unwrap();
        assert_eq!(reply.resets_at, Some(at("2026-12-07T05:00:00Z")));
    }

    #[test]
    fn a_weekly_reply_with_a_date_and_a_zone() {
        let now = at("2026-12-05T05:06:00Z");
        let reply = parse(
            "You've hit your weekly limit · resets Dec 8, 6pm (America/New_York)",
            now,
        )
        .unwrap();
        assert_eq!(reply.window, LimitWindow::Week);
        assert_eq!(reply.resets_at, Some(at("2026-12-08T23:00:00Z")));
    }

    #[test]
    fn the_harnesses_own_words_with_and_without_a_reset() {
        let now = at("2026-12-05T05:00:00Z");
        let reply = parse(
            "Claude weekly limit reached — the turn was blocked. It resets Dec 8, 11:00pm (UTC).",
            now,
        )
        .unwrap();
        assert_eq!(reply.window, LimitWindow::Week);
        assert_eq!(reply.resets_at, Some(at("2026-12-08T23:00:00Z")));
        let reply = parse(
            "Claude 5-hour limit reached — the turn was blocked. Try again after it resets.",
            now,
        )
        .unwrap();
        assert_eq!(
            reply,
            LimitReply {
                window: LimitWindow::FiveHour,
                resets_at: None
            }
        );
    }

    #[test]
    fn rate_limit_headers_say_which_window_is_full_and_when_it_resets() {
        let now = at("2026-12-07T09:06:00Z");
        let headers = |pairs: &[(&str, &str)]| {
            let mut map = reqwest::header::HeaderMap::new();
            for (k, v) in pairs {
                map.insert(
                    reqwest::header::HeaderName::from_bytes(format!("anthropic-ratelimit-unified-{k}").as_bytes()).unwrap(),
                    v.parse().unwrap(),
                );
            }
            map
        };
        let week = headers(&[
            ("status", "rejected"),
            ("5h-utilization", "0.11"),
            ("5h-reset", "1796648400"),
            ("7d-utilization", "1.0"),
            ("7d-reset", "1796810400"),
        ]);
        assert_eq!(
            from_headers(&week, now),
            Some(LimitReply { window: LimitWindow::Week, resets_at: Some(at("2026-12-09T10:00:00Z")) })
        );
        let room = headers(&[("status", "allowed"), ("7d-utilization", "0.4")]);
        assert_eq!(from_headers(&room, now), None);
        assert_eq!(from_headers(&reqwest::header::HeaderMap::new(), now), None);
    }

    #[test]
    fn a_model_limit_a_bare_429_and_a_year_boundary() {
        let now = at("2026-12-30T10:00:00Z");
        let reply = parse("You've hit your Fable limit · resets Jan 2, 8am (UTC)", now).unwrap();
        assert_eq!(reply.window, LimitWindow::Other);
        assert_eq!(reply.resets_at, Some(at("2027-01-02T08:00:00Z")));
        let reply = parse("429 Too Many Requests", now).unwrap();
        assert_eq!(
            reply,
            LimitReply {
                window: LimitWindow::Other,
                resets_at: None
            }
        );
        assert_eq!(parse("Claude is overloaded right now", now), None);
        assert_eq!(parse("Not logged in · Please run /login", now), None);
    }
}
