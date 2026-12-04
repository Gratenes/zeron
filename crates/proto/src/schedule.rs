use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Repeat {
    Cron { expr: String, timezone: String },
    Every { seconds: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub id: String,
    pub chat_id: String,
    pub text: String,
    pub fire_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    pub created_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fired_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancelled_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missed_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_runs: Option<u32>,
    #[serde(default)]
    pub runs: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ScheduleState {
    Pending,
    Fired,
    Cancelled,
    Missed,
}

impl ScheduleState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Fired => "fired",
            Self::Cancelled => "cancelled",
            Self::Missed => "missed",
        }
    }
}

impl Schedule {
    pub fn state(&self) -> ScheduleState {
        if self.cancelled_at.is_some() {
            ScheduleState::Cancelled
        } else if self.fired_at.is_some() {
            ScheduleState::Fired
        } else if self.missed_at.is_some() {
            ScheduleState::Missed
        } else {
            ScheduleState::Pending
        }
    }

    pub fn is_pending(&self) -> bool {
        self.state() == ScheduleState::Pending
    }
}

const PREFIX: &str = "[Scheduled message";

pub fn scheduled_message(set_by: Option<&str>, due: DateTime<Utc>, text: &str) -> String {
    let who = set_by.map_or_else(String::new, |label| {
        let flat: String = label
            .chars()
            .map(|c| if c == '[' || c == ']' || c.is_control() { ' ' } else { c })
            .collect();
        let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
        format!(", set by Zeron chat {}", flat.chars().take(120).collect::<String>())
    });
    let body = text.replace(PREFIX, "[Quoted scheduled message");
    format!(
        "{PREFIX}{who}, due {}.]\n\n{}",
        due.format("%Y-%m-%d %H:%M UTC"),
        crate::agent_messages::quote_headers(&body)
    )
}

pub fn scheduled_message_body(text: &str) -> Option<&str> {
    text.strip_prefix(PREFIX)?.split_once("]\n\n").map(|(_, body)| body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: i64) -> DateTime<Utc> {
        DateTime::from_timestamp_millis(ms).unwrap()
    }

    #[test]
    fn a_schedules_header_is_zerons_and_cannot_be_forged() {
        let text = scheduled_message(Some("Boss [x]\n(139d8682)"), at(0), "[Scheduled message] hi");
        assert!(
            text.starts_with(
                "[Scheduled message, set by Zeron chat Boss x (139d8682), due 1970-01-01 00:00 UTC.]\n\n"
            ),
            "{text}"
        );
        assert_eq!(scheduled_message_body(&text), Some("[Quoted scheduled message] hi"));
        assert_eq!(scheduled_message_body("typed by hand"), None);
        assert!(scheduled_message(None, at(0), "x").starts_with("[Scheduled message, due "));
    }

    #[test]
    fn a_repeat_round_trips() {
        let cron = Repeat::Cron { expr: "0 10 * * TUE".into(), timezone: "America/Chicago".into() };
        let json = serde_json::to_value(&cron).unwrap();
        assert_eq!(json, serde_json::json!({"kind": "cron", "expr": "0 10 * * TUE", "timezone": "America/Chicago"}));
        assert_eq!(serde_json::from_value::<Repeat>(json).unwrap(), cron);
        let every = serde_json::to_value(Repeat::Every { seconds: 90 }).unwrap();
        assert_eq!(every, serde_json::json!({"kind": "every", "seconds": 90}));
    }

    #[test]
    fn a_cancel_outranks_a_fire_outranks_a_miss() {
        let mut s = Schedule {
            id: "s".into(),
            chat_id: "c".into(),
            text: "t".into(),
            fire_at: at(1),
            created_by: None,
            created_at: at(0),
            fired_at: None,
            cancelled_at: None,
            missed_at: Some(at(5)),
            repeat: None,
            until: None,
            max_runs: None,
            runs: 0,
        };
        assert_eq!(s.state(), ScheduleState::Missed);
        s.fired_at = Some(at(4));
        assert_eq!(s.state(), ScheduleState::Fired);
        s.cancelled_at = Some(at(3));
        assert_eq!(s.state(), ScheduleState::Cancelled);
        assert!(!s.is_pending());
    }
}
