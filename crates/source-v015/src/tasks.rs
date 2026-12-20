/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use calcard::icalendar::{
    ICalendarMethod, ICalendarParticipationStatus, ICalendarProperty, ICalendarRecurrenceRule,
};
use model::{
    GlobalBatch, GlobalPage, Issue, IssueKind, RegistryKey, Severity, Subject, TaskRecord,
};
use registry::{
    jmap::IntoValue,
    schema::structs::{
        Task, TaskCalendarItipContents, TaskCalendarItipMessage, TaskStatus, TaskStatusPending,
    },
    types::{datetime::UTCDateTime, list::List, map::Map},
};
use source_v016::trc_error;
use store::{
    Deserialize, IterateParams, SUBSPACE_TASK_QUEUE, Store, U32_LEN, U64_LEN, ValueKey, rkyv,
    write::{AlignedBytes, AnyClass, Archive, ValueClass, key::DeserializeBigEndian},
};
use types::id::Id;

use crate::links::item_id;

const IMIP_PAYLOAD: u8 = 5;
const PAYLOAD_KEY_LEN: usize = 2 * U64_LEN + 2 * U32_LEN + 1;
const EPOCH_OFFSET: u64 = 1_632_280_000;

#[derive(Debug, Clone, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
#[rkyv(crate = rkyv)]
pub(crate) struct ItipMessages {
    pub(crate) messages: Vec<ItipMessage>,
}

#[derive(Debug, Clone, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
#[rkyv(crate = rkyv)]
pub(crate) struct ItipMessage {
    pub(crate) from: String,
    pub(crate) from_organizer: bool,
    pub(crate) to: Vec<String>,
    pub(crate) summary: ItipSummary,
    pub(crate) message: String,
}

#[derive(Debug, Clone, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize, serde::Serialize)]
#[rkyv(crate = rkyv)]
pub(crate) enum ItipSummary {
    Invite(Vec<ItipField>),
    Update {
        method: ICalendarMethod,
        current: Vec<ItipField>,
        previous: Vec<ItipField>,
    },
    Cancel(Vec<ItipField>),
    Rsvp {
        part_stat: ICalendarParticipationStatus,
        current: Vec<ItipField>,
    },
}

#[derive(Debug, Clone, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize, serde::Serialize)]
#[rkyv(crate = rkyv)]
pub(crate) struct ItipField {
    pub(crate) name: ICalendarProperty,
    pub(crate) value: ItipValue,
}

#[derive(Debug, Clone, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize, serde::Serialize)]
#[rkyv(crate = rkyv)]
#[serde(tag = "type", content = "value")]
pub(crate) enum ItipValue {
    Text(String),
    Time(ItipTime),
    Rrule(Box<ICalendarRecurrenceRule>),
    Participants(Vec<ItipParticipant>),
}

#[derive(Debug, Clone, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize, serde::Serialize)]
#[rkyv(crate = rkyv)]
pub(crate) struct ItipTime {
    pub(crate) start: i64,
    pub(crate) tz_id: u16,
}

#[derive(Debug, Clone, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize, serde::Serialize)]
#[rkyv(crate = rkyv)]
pub(crate) struct ItipParticipant {
    pub(crate) email: String,
    pub(crate) name: Option<String>,
    pub(crate) is_organizer: bool,
}

struct Pending {
    id: u64,
    account_id: u32,
    document_id: u32,
    due: u64,
    payload: Vec<u8>,
}

impl Pending {
    fn convert(self) -> Result<TaskRecord, String> {
        let messages = <Archive<AlignedBytes> as Deserialize>::deserialize(&self.payload)
            .and_then(|archive| archive.deserialize::<ItipMessages>())
            .map_err(|err| err.to_string())?
            .messages
            .into_iter()
            .map(|message| {
                Ok(TaskCalendarItipContents {
                    from: message.from,
                    to: Map::new(message.to),
                    is_from_organizer: message.from_organizer,
                    i_calendar_data: message.message,
                    summary: serde_json::to_string(&message.summary)?,
                })
            })
            .collect::<Result<List<_>, serde_json::Error>>()
            .map_err(|err| err.to_string())?;
        let due = UTCDateTime::from_timestamp(i64::try_from(self.due).unwrap_or_default());
        let task = Task::CalendarItipMessage(TaskCalendarItipMessage {
            messages,
            account_id: Id::from(self.account_id),
            document_id: Id::from(self.document_id),
            status: TaskStatus::Pending(TaskStatusPending {
                created_at: due,
                due,
            }),
        });
        Ok(TaskRecord {
            id: self.id,
            json: serde_json::to_value(task.into_value()).map_err(|err| err.to_string())?,
        })
    }
}

pub(crate) async fn page(store: &Store) -> model::Result<GlobalPage> {
    let key = |fill: u8| {
        let mut key = Vec::with_capacity(PAYLOAD_KEY_LEN);
        key.extend_from_slice(&[u8::MAX; U64_LEN]);
        key.resize(PAYLOAD_KEY_LEN, fill);
        ValueKey::from(ValueClass::Any(AnyClass {
            subspace: SUBSPACE_TASK_QUEUE,
            key,
        }))
    };
    let mut pending = Vec::new();
    store
        .iterate(
            IterateParams::new(key(0), key(u8::MAX)).ascending(),
            |key, value| {
                if key.len() == PAYLOAD_KEY_LEN && key.get(U64_LEN + U32_LEN) == Some(&IMIP_PAYLOAD)
                {
                    let epoch = key.deserialize_be_u64(U64_LEN + 2 * U32_LEN + 1)?;
                    pending.push(Pending {
                        id: item_id(key),
                        account_id: key.deserialize_be_u32(U64_LEN)?,
                        document_id: key.deserialize_be_u32(U64_LEN + U32_LEN + 1)?,
                        due: (epoch >> 32) + EPOCH_OFFSET,
                        payload: value.to_vec(),
                    });
                }
                Ok(true)
            },
        )
        .await
        .map_err(trc_error)?;
    let mut records = Vec::with_capacity(pending.len());
    let mut issues = Vec::new();
    for task in pending {
        let id = task.id;
        match task.convert() {
            Ok(record) => records.push(record),
            Err(err) => issues.push(Issue::new(
                Severity::Error,
                IssueKind::Skipped,
                Subject::Registry(RegistryKey::new(TaskRecord::OBJECT, id)),
                format!("undecodable v0.15 calendar invitation: {err}"),
            )),
        }
    }
    records.sort_unstable_by_key(|record| record.id);
    Ok(GlobalPage {
        batch: GlobalBatch::Tasks(records),
        issues,
        next: None,
        resume: None,
    })
}

#[cfg(test)]
mod tests {
    use store::{Serialize, write::Archiver};

    use super::*;

    // A queued invitation keeps its recipients, its calendar data and its due time
    #[test]
    fn converts_pending_invitations() {
        let payload = Archiver::new(ItipMessages {
            messages: vec![ItipMessage {
                from: "alice@example.org".into(),
                from_organizer: true,
                to: vec!["bob@example.net".into()],
                summary: ItipSummary::Invite(vec![ItipField {
                    name: ICalendarProperty::Summary,
                    value: ItipValue::Text("Planning".into()),
                }]),
                message: "BEGIN:VCALENDAR".into(),
            }],
        })
        .serialize()
        .expect("payload");
        let pending = |payload| Pending {
            id: 9,
            account_id: 3,
            document_id: 4,
            due: 1_800_000_000,
            payload,
        };
        let record = pending(payload).convert().expect("record");
        assert_eq!(record.id, 9);
        let task = &record.json;
        assert_eq!(task["@type"], "CalendarItipMessage");
        assert_eq!(task["accountId"], Id::from(3u32).to_string());
        assert_eq!(
            task["status"]["due"],
            UTCDateTime::from_timestamp(1_800_000_000).to_string()
        );
        let message = &task["messages"]["0"];
        assert_eq!(message["from"], "alice@example.org");
        assert_eq!(message["to"]["bob@example.net"], true);
        assert_eq!(message["isFromOrganizer"], true);
        assert_eq!(message["iCalendarData"], "BEGIN:VCALENDAR");
        assert!(
            message["summary"]
                .as_str()
                .is_some_and(|summary| summary.contains("Planning"))
        );
        assert!(pending(b"broken".to_vec()).convert().is_err());
    }
}
