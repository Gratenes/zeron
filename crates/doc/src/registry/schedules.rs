use super::*;
use zeron_proto::{Repeat, Schedule};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSchedule {
    id: String,
    chat_id: String,
    text: String,
    fire_at: i64,
    #[serde(default)]
    created_by: Option<String>,
    #[serde(default)]
    created_at: i64,
    #[serde(default)]
    fired_at: Option<i64>,
    #[serde(default)]
    cancelled_at: Option<i64>,
    #[serde(default)]
    missed_at: Option<i64>,
    #[serde(default)]
    repeat: Option<Repeat>,
    #[serde(default)]
    until: Option<i64>,
    #[serde(default)]
    max_runs: Option<u32>,
    #[serde(default)]
    runs: u32,
}

fn ms(ms: i64) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(ms).unwrap_or_default()
}

impl From<RawSchedule> for Schedule {
    fn from(raw: RawSchedule) -> Self {
        Schedule {
            id: raw.id,
            chat_id: raw.chat_id,
            text: raw.text,
            fire_at: ms(raw.fire_at),
            created_by: raw.created_by,
            created_at: ms(raw.created_at),
            fired_at: raw.fired_at.map(ms),
            cancelled_at: raw.cancelled_at.map(ms),
            missed_at: raw.missed_at.map(ms),
            repeat: raw.repeat,
            until: raw.until.map(ms),
            max_runs: raw.max_runs,
            runs: raw.runs,
        }
    }
}

impl RegistryDoc {
    pub fn create_schedule(&mut self, schedule: &Schedule) {
        let set = fields([
            ("id", json!(schedule.id)),
            ("chatId", json!(schedule.chat_id)),
            ("text", json!(schedule.text)),
            ("fireAt", json!(schedule.fire_at.timestamp_millis())),
            ("createdBy", opt_str(schedule.created_by.as_deref())),
            ("createdAt", json!(schedule.created_at.timestamp_millis())),
            ("repeat", serde_json::to_value(&schedule.repeat).unwrap_or(Value::Null)),
            ("until", opt_ms(schedule.until)),
            ("maxRuns", schedule.max_runs.map_or(Value::Null, |n| json!(n))),
            ("runs", json!(0)),
        ]);
        self.write(KIND_SCHEDULES, &schedule.id, OpKind::Upsert, set);
    }

    pub fn schedule(&self, id: &str) -> Option<Schedule> {
        self.overlay_row(KIND_SCHEDULES, id)
            .and_then(|row| row_to::<RawSchedule>(&row))
            .map(Schedule::from)
    }

    pub fn read_schedules(&self) -> Vec<Schedule> {
        let mut all: Vec<Schedule> = self
            .overlay_rows(KIND_SCHEDULES)
            .iter()
            .filter_map(row_to::<RawSchedule>)
            .map(Schedule::from)
            .collect();
        all.sort_by(|a, b| a.fire_at.cmp(&b.fire_at).then(a.id.cmp(&b.id)));
        all
    }

    fn stamp(&mut self, id: &str, set: BTreeMap<String, Value>) -> bool {
        if !self.schedule(id).is_some_and(|s| s.is_pending()) {
            return false;
        }
        self.write(KIND_SCHEDULES, id, OpKind::Update, set);
        true
    }

    pub fn cancel_schedule(&mut self, id: &str, at: DateTime<Utc>) -> bool {
        self.stamp(id, fields([("cancelledAt", json!(at.timestamp_millis()))]))
    }

    pub fn fire_schedule(&mut self, id: &str, at: DateTime<Utc>, next: Option<DateTime<Utc>>) -> bool {
        let Some(runs) = self.schedule(id).map(|s| s.runs) else {
            return false;
        };
        let mut set = fields([("runs", json!(runs + 1))]);
        match next {
            Some(next) => set.insert("fireAt".into(), json!(next.timestamp_millis())),
            None => set.insert("firedAt".into(), json!(at.timestamp_millis())),
        };
        self.stamp(id, set)
    }

    pub fn skip_schedule(&mut self, id: &str, at: DateTime<Utc>, next: Option<DateTime<Utc>>) -> bool {
        let set = match next {
            Some(next) => fields([("fireAt", json!(next.timestamp_millis()))]),
            None => fields([("missedAt", json!(at.timestamp_millis()))]),
        };
        self.stamp(id, set)
    }
}
