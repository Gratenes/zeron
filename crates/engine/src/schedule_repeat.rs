use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use croner::Cron;
use croner::parser::{CronParser, Seconds, Year};
use serde::Deserialize;
use zeron_proto::{Repeat, Schedule};

pub const MIN_EVERY_SECONDS: u64 = 60;
pub const MAX_EVERY_SECONDS: u64 = 366 * 24 * 3600;
pub const MAX_RUNS_LIMIT: u32 = 10_000;
pub const MAX_RECURRING_PER_CHAT: usize = 25;
pub const MAX_RECURRING_PER_AGENT: usize = 10;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RepeatSpec {
    pub cron: Option<String>,
    pub timezone: Option<String>,
    pub every_seconds: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub repeat: Option<Repeat>,
    pub first: DateTime<Utc>,
}

fn parse_cron(expr: &str) -> Result<Cron, String> {
    CronParser::builder()
        .seconds(Seconds::Disallowed)
        .year(Year::Disallowed)
        .build()
        .parse(expr)
        .map_err(|e| format!("'cron' {expr:?} isn't a valid 5-field cron expression: {e}"))
}

fn parse_zone(name: &str) -> Result<Tz, String> {
    name.parse::<Tz>()
        .map_err(|_| format!("'timezone' {name:?} isn't an IANA zone name (like America/New_York)"))
}

pub fn next_after(repeat: &Repeat, due: DateTime<Utc>, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
    match repeat {
        Repeat::Every { seconds } => {
            let step = i64::try_from(*seconds).ok().filter(|s| *s > 0)?;
            if after < due {
                return Some(due);
            }
            let k = (after - due).num_seconds().div_euclid(step) + 1;
            due.checked_add_signed(Duration::seconds(k.checked_mul(step)?))
        }
        Repeat::Cron { expr, timezone } => {
            let tz = parse_zone(timezone).ok()?;
            parse_cron(expr)
                .ok()?
                .find_next_occurrence(&after.with_timezone(&tz), false)
                .ok()
                .map(|t| t.with_timezone(&Utc))
        }
    }
}

pub fn next_run(schedule: &Schedule, now: DateTime<Utc>, counts: bool) -> Option<DateTime<Utc>> {
    let repeat = schedule.repeat.as_ref()?;
    if counts && schedule.max_runs.is_some_and(|max| schedule.runs + 1 >= max) {
        return None;
    }
    next_after(repeat, schedule.fire_at, now).filter(|next| schedule.until.is_none_or(|until| *next <= until))
}

pub fn upcoming(schedule: &Schedule, n: usize) -> Vec<DateTime<Utc>> {
    let mut s = schedule.clone();
    let mut fires = vec![s.fire_at];
    while fires.len() < n {
        match next_run(&s, s.fire_at, true) {
            Some(next) => {
                s.runs += 1;
                s.fire_at = next;
                fires.push(next);
            }
            None => break,
        }
    }
    fires
}

pub fn plan(
    spec: Option<&RepeatSpec>,
    fire_at: Option<DateTime<Utc>>,
    until: Option<DateTime<Utc>>,
    max_runs: Option<u32>,
    now: DateTime<Utc>,
) -> Result<Plan, String> {
    let Some(spec) = spec else {
        if until.is_some() || max_runs.is_some() {
            return Err("'until' and 'max_runs' are for recurring schedules (give 'cron' or 'every_seconds')".into());
        }
        let first = fire_at.ok_or("give one of 'at', 'in_seconds', 'cron' or 'every_seconds'")?;
        if first <= now {
            return Err("that time has already passed".into());
        }
        return Ok(Plan { repeat: None, first });
    };
    if let Some(max) = max_runs
        && !(1..=MAX_RUNS_LIMIT).contains(&max)
    {
        return Err(format!("'max_runs' is 1 to {MAX_RUNS_LIMIT}"));
    }
    let (repeat, first) = match (&spec.cron, spec.every_seconds) {
        (Some(_), Some(_)) => return Err("give either 'cron' or 'every_seconds', not both".into()),
        (None, None) => return Err("a recurring schedule needs 'cron' or 'every_seconds'".into()),
        (None, Some(seconds)) => {
            if spec.timezone.is_some() {
                return Err("'timezone' goes with 'cron', not 'every_seconds'".into());
            }
            if !(MIN_EVERY_SECONDS..=MAX_EVERY_SECONDS).contains(&seconds) {
                return Err(format!("'every_seconds' is {MIN_EVERY_SECONDS} to {MAX_EVERY_SECONDS}"));
            }
            let first = match fire_at {
                Some(first) if first <= now => {
                    return Err("the first fire ('at'/'in_seconds') must be in the future".into());
                }
                Some(first) => first,
                None => now + Duration::seconds(seconds as i64),
            };
            (Repeat::Every { seconds }, first)
        }
        (Some(expr), None) => {
            if fire_at.is_some() {
                return Err("a 'cron' works out its own first fire: leave out 'at' and 'in_seconds'".into());
            }
            let timezone = spec
                .timezone
                .as_deref()
                .ok_or("'timezone' is required with 'cron' (an IANA name like America/New_York)")?;
            parse_cron(expr)?;
            parse_zone(timezone)?;
            let repeat = Repeat::Cron { expr: expr.trim().to_owned(), timezone: timezone.to_owned() };
            let first = next_after(&repeat, now, now).ok_or_else(|| format!("'cron' {expr:?} never matches"))?;
            (repeat, first)
        }
    };
    if let Some(until) = until
        && until < first
    {
        return Err(format!("'until' is before the first fire ({})", first.to_rfc3339()));
    }
    Ok(Plan { repeat: Some(repeat), first })
}

pub fn format_fire(at: DateTime<Utc>, repeat: Option<&Repeat>) -> String {
    match repeat {
        Some(Repeat::Cron { timezone, .. }) => timezone
            .parse::<Tz>()
            .map_or_else(|_| at.to_rfc3339(), |tz| at.with_timezone(&tz).to_rfc3339()),
        _ => at.to_rfc3339(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc)
    }

    fn cron(expr: &str, zone: &str) -> RepeatSpec {
        RepeatSpec { cron: Some(expr.into()), timezone: Some(zone.into()), ..Default::default() }
    }

    fn fires(spec: &RepeatSpec, now: &str, n: usize) -> Vec<String> {
        fires_bounded(spec, now, None, None, n)
    }

    fn fires_bounded(spec: &RepeatSpec, now: &str, until: Option<&str>, max: Option<u32>, n: usize) -> Vec<String> {
        let p = plan(Some(spec), None, until.map(utc), max, utc(now)).unwrap();
        let s = Schedule {
            id: "s".into(),
            chat_id: "c".into(),
            text: "t".into(),
            fire_at: p.first,
            created_by: None,
            created_at: utc(now),
            fired_at: None,
            cancelled_at: None,
            missed_at: None,
            repeat: p.repeat,
            until: until.map(utc),
            max_runs: max,
            runs: 0,
        };
        upcoming(&s, n).into_iter().map(|t| t.format("%Y-%m-%dT%H:%MZ").to_string()).collect()
    }

    fn refused(spec: Option<&RepeatSpec>, fire_at: Option<&str>, until: Option<&str>, max: Option<u32>) -> String {
        plan(spec, fire_at.map(utc), until.map(utc), max, utc("2026-11-11T12:00:00Z")).unwrap_err()
    }

    #[test]
    fn a_time_in_a_spring_forward_gap_fires_just_after_it_that_day() {
        assert_eq!(
            fires(&cron("30 2 * * *", "America/New_York"), "2026-03-07T00:00:00Z", 3),
            ["2026-03-07T07:30Z", "2026-03-08T07:00Z", "2026-03-09T06:30Z"]
        );
    }

    #[test]
    fn a_time_that_happens_twice_in_a_fall_back_fires_once_at_the_first() {
        assert_eq!(
            fires(&cron("30 1 * * *", "America/New_York"), "2026-10-31T12:00:00Z", 3),
            ["2026-11-01T05:30Z", "2026-11-02T06:30Z", "2026-11-03T06:30Z"]
        );
    }

    #[test]
    fn hourly_patterns_fire_each_real_hour_across_dst() {
        assert_eq!(
            fires(&cron("0 * * * *", "America/New_York"), "2026-11-01T03:30:00Z", 4),
            ["2026-11-01T04:00Z", "2026-11-01T05:00Z", "2026-11-01T06:00Z", "2026-11-01T07:00Z"]
        );
        assert_eq!(
            fires(&cron("0 * * * *", "America/New_York"), "2026-03-08T05:30:00Z", 3),
            ["2026-03-08T06:00Z", "2026-03-08T07:00Z", "2026-03-08T08:00Z"]
        );
    }

    #[test]
    fn weekday_names_last_day_and_nth_weekday() {
        assert_eq!(
            fires(&cron("15 22 * * SUN", "America/Chicago"), "2026-11-11T00:00:00Z", 2),
            ["2026-11-16T04:15Z", "2026-11-23T04:15Z"]
        );
        assert_eq!(
            fires(&cron("0 9 L * *", "UTC"), "2028-02-01T00:00:00Z", 2),
            ["2028-02-29T09:00Z", "2028-03-31T09:00Z"]
        );
        assert_eq!(
            fires(&cron("0 9 * * FRI#L", "UTC"), "2026-11-01T00:00:00Z", 2),
            ["2026-11-27T09:00Z", "2026-12-25T09:00Z"]
        );
    }

    #[test]
    fn the_first_fire_is_strictly_after_now() {
        let spec = cron("0 9 * * *", "UTC");
        let first = |now| plan(Some(&spec), None, None, None, utc(now)).unwrap().first;
        assert_eq!(first("2026-11-11T09:00:00Z"), utc("2026-11-12T09:00:00Z"));
        assert_eq!(first("2026-11-11T08:59:59Z"), utc("2026-11-11T09:00:00Z"));
        let every = RepeatSpec { every_seconds: Some(3600), ..Default::default() };
        let now = utc("2026-11-11T12:00:00Z");
        assert!(plan(Some(&every), Some(now), None, None, now).is_err());
        assert_eq!(plan(Some(&every), None, None, None, now).unwrap().first, utc("2026-11-11T13:00:00Z"));
    }

    #[test]
    fn every_seconds_keeps_its_phase_and_skips_what_is_past() {
        let every = Repeat::Every { seconds: 3600 };
        let due = utc("2026-11-11T12:00:00Z");
        assert_eq!(next_after(&every, due, utc("2026-11-11T12:00:05Z")), Some(utc("2026-11-11T13:00:00Z")));
        assert_eq!(next_after(&every, due, utc("2026-11-11T17:30:00Z")), Some(utc("2026-11-11T18:00:00Z")));
        assert_eq!(next_after(&every, due, utc("2026-11-11T13:00:00Z")), Some(utc("2026-11-11T14:00:00Z")));
    }

    #[test]
    fn until_and_max_runs_bound_the_fires() {
        let daily = cron("0 9 * * *", "UTC");
        assert_eq!(fires_bounded(&daily, "2026-11-11T00:00:00Z", None, Some(2), 5).len(), 2);
        assert_eq!(
            fires_bounded(&daily, "2026-11-11T00:00:00Z", Some("2026-11-13T09:00:00Z"), None, 5),
            ["2026-11-11T09:00Z", "2026-11-12T09:00Z", "2026-11-13T09:00Z"]
        );
    }

    #[test]
    fn a_new_schedule_is_checked_loudly() {
        let ok = cron("0 9 * * *", "America/New_York");
        let with = |f: &dyn Fn(&mut RepeatSpec)| {
            let mut s = ok.clone();
            f(&mut s);
            s
        };
        for (spec, want) in [
            (with(&|s| s.timezone = None), "'timezone' is required"),
            (with(&|s| s.timezone = Some("Mars/Base".into())), "isn't an IANA zone"),
            (with(&|s| s.cron = Some("0 0 9 * * *".into())), "valid 5-field"),
            (with(&|s| s.cron = Some("61 9 * * *".into())), "valid 5-field"),
            (with(&|s| s.cron = Some("0 9 30 2 *".into())), "never matches"),
            (with(&|s| s.every_seconds = Some(3600)), "not both"),
            (RepeatSpec { every_seconds: Some(59), ..Default::default() }, "60 to"),
            (RepeatSpec { every_seconds: Some(3600), timezone: Some("UTC".into()), ..Default::default() }, "goes with 'cron'"),
            (RepeatSpec::default(), "needs 'cron' or 'every_seconds'"),
        ] {
            let err = refused(Some(&spec), None, None, None);
            assert!(err.contains(want), "{spec:?}: {err}");
        }
        assert!(refused(Some(&ok), Some("2026-11-12T00:00:00Z"), None, None).contains("own first fire"));
        assert!(refused(Some(&ok), None, Some("2026-11-11T12:30:00Z"), None).contains("before the first fire"));
        assert!(refused(Some(&ok), None, None, Some(0)).contains("'max_runs' is 1 to"));
        assert!(refused(None, Some("2026-11-12T00:00:00Z"), Some("2026-12-01T00:00:00Z"), None).contains("for recurring"));
        assert!(refused(None, None, None, None).contains("give one of"));
        assert!(refused(None, Some("2020-01-01T00:00:00Z"), None, None).contains("already passed"));
    }

    #[test]
    fn the_floor_is_one_minute() {
        let now = utc("2026-11-11T12:00:00Z");
        let every = |s| RepeatSpec { every_seconds: Some(s), ..Default::default() };
        assert!(plan(Some(&every(59)), None, None, None, now).is_err());
        assert_eq!(plan(Some(&every(60)), None, None, None, now).unwrap().first, utc("2026-11-11T12:01:00Z"));
        assert_eq!(
            fires(&cron("* * * * *", "UTC"), "2026-11-11T12:00:30Z", 3),
            ["2026-11-11T12:01Z", "2026-11-11T12:02Z", "2026-11-11T12:03Z"]
        );
    }
}
