/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs LLC <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::borrow::Cow;

use groupware::calendar::{Calendar, MAX_SORT_ORDER, color::CssColor};
use model::{
    AppleCalendarProperty as AppleProperty, DeadPropertyRecord, DeadPropertyTag, Explanation,
    IssueKind, Severity, WriteOutcome,
};

use crate::mail::issue;

#[derive(Default)]
pub(crate) struct AppleCalendar {
    color: Option<String>,
    order: Option<String>,
}

impl AppleCalendar {
    pub(crate) fn take(record: &DeadPropertyRecord) -> (Cow<'_, DeadPropertyRecord>, Self) {
        let mut found = Self::default();
        let starts_apple = |tag: &DeadPropertyTag| matches!(tag, DeadPropertyTag::ElementStart { name, attrs } if AppleProperty::parse(name, attrs.as_deref()).is_some());
        if !record.0.iter().any(starts_apple) {
            return (Cow::Borrowed(record), found);
        }
        let mut kept = Vec::with_capacity(record.0.len());
        let mut depth = 0usize;
        let mut capturing: Option<(AppleProperty, String)> = None;
        for tag in &record.0 {
            match (&mut capturing, tag) {
                (Some(_), DeadPropertyTag::ElementStart { .. }) => depth += 1,
                (Some((_, text)), DeadPropertyTag::Text(value)) => {
                    if depth == 1 {
                        text.push_str(value);
                    }
                }
                (Some(_), DeadPropertyTag::ElementEnd) => {
                    depth -= 1;
                    if depth == 0
                        && let Some((property, text)) = capturing.take()
                    {
                        match property {
                            AppleProperty::Color => found.color = Some(text),
                            AppleProperty::Order => found.order = Some(text),
                        }
                    }
                }
                (None, DeadPropertyTag::ElementStart { name, attrs }) => {
                    match (depth, AppleProperty::parse(name, attrs.as_deref())) {
                        (0, Some(property)) => {
                            capturing = Some((property, String::new()));
                            depth = 1;
                        }
                        _ => {
                            depth += 1;
                            kept.push(tag.clone());
                        }
                    }
                }
                (None, DeadPropertyTag::ElementEnd) => {
                    depth = depth.saturating_sub(1);
                    kept.push(tag.clone());
                }
                (None, DeadPropertyTag::Text(_)) => kept.push(tag.clone()),
            }
        }
        (Cow::Owned(DeadPropertyRecord(kept)), found)
    }

    pub(crate) fn apply(
        self,
        calendar: &mut Calendar,
        owner: u32,
        document_id: u32,
        outcome: &mut WriteOutcome,
    ) {
        if self.color.is_none() && self.order.is_none() {
            return;
        }
        let Some(preferences) = calendar
            .preferences
            .iter()
            .position(|preferences| preferences.account_id == owner)
            .or_else(|| (!calendar.preferences.is_empty()).then_some(0))
            .and_then(|index| calendar.preferences.get_mut(index))
        else {
            let report = Report {
                account_id: owner,
                document_id,
            };
            for (property, value) in [
                (AppleProperty::Color, self.color),
                (AppleProperty::Order, self.order),
            ] {
                if let Some(value) = value {
                    report.push(
                        outcome,
                        Severity::Warning,
                        IssueKind::Dropped,
                        format!(
                            "{} {value} was dropped, the calendar has no preferences to hold it",
                            property.label()
                        ),
                    );
                }
            }
            return;
        };
        let report = Report {
            account_id: preferences.account_id,
            document_id,
        };
        if let Some(value) = self.color {
            match CssColor::parse_rgb(value.trim()) {
                Some(rgb) => match &preferences.color {
                    None => {
                        preferences.color = Some(CssColor::Rgb(rgb).to_string());
                        report.push(
                            outcome,
                            Severity::Info,
                            IssueKind::Changed,
                            format!("the CalDAV calendar color {value} became the calendar color"),
                        );
                    }
                    Some(current) if CssColor::parse_rgb(current) == Some(rgb) => {
                        report.push(
                            outcome,
                            Severity::Info,
                            IssueKind::Changed,
                            format!("the CalDAV calendar color {value} matches the calendar color"),
                        );
                    }
                    Some(current) => report.push(
                        outcome,
                        Severity::Warning,
                        IssueKind::Changed,
                        format!(
                            "the CalDAV calendar color {value} differs from the JMAP color {current}; v1 keeps one color per user and the JMAP color is kept"
                        ),
                    ),
                },
                None => report.push(
                    outcome,
                    Severity::Warning,
                    IssueKind::Dropped,
                    format!("the CalDAV calendar color {value} is not a color v1 accepts"),
                ),
            }
        }
        if let Some(value) = self.order {
            match value
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|order| *order < MAX_SORT_ORDER)
            {
                Some(order) if preferences.sort_order == 0 || preferences.sort_order == order => {
                    preferences.sort_order = order;
                    report.push(
                        outcome,
                        Severity::Info,
                        IssueKind::Changed,
                        format!("the CalDAV calendar order {value} became the calendar sort order"),
                    );
                }
                Some(_) => report.push(
                    outcome,
                    Severity::Warning,
                    IssueKind::Changed,
                    format!(
                        "the CalDAV calendar order {value} differs from the JMAP sort order {}; v1 keeps one order per user and the JMAP sort order is kept",
                        preferences.sort_order
                    ),
                ),
                None => report.push(
                    outcome,
                    Severity::Warning,
                    IssueKind::Dropped,
                    format!("the CalDAV calendar order {value} is not an order v1 accepts"),
                ),
            }
        }
    }
}

struct Report {
    account_id: u32,
    document_id: u32,
}

impl Report {
    fn push(
        &self,
        outcome: &mut WriteOutcome,
        severity: Severity,
        kind: IssueKind,
        message: String,
    ) {
        outcome.issues.push(
            issue(
                severity,
                kind,
                model::Collection::Calendar,
                self.document_id,
                message,
            )
            .explaining(Explanation::AppleCalendar(self.account_id)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLOR: &str = "calendar-color";
    const ORDER: &str = "calendar-order";

    fn start(name: &str, attrs: Option<&str>) -> DeadPropertyTag {
        DeadPropertyTag::ElementStart {
            name: name.into(),
            attrs: attrs.map(Into::into),
        }
    }

    fn text(value: &str) -> DeadPropertyTag {
        DeadPropertyTag::Text(value.into())
    }

    // Apple calendar-color and calendar-order leave the dead properties; other properties stay.
    #[test]
    fn apple_properties_are_taken_out() {
        let apple = Some("xmlns=\"http://apple.com/ns/ical/\"");
        let record = DeadPropertyRecord(vec![
            start(COLOR, apple),
            text("#FF0000FF"),
            DeadPropertyTag::ElementEnd,
            start("other", Some("xmlns=\"urn:example\"")),
            start("inner", None),
            text("x"),
            DeadPropertyTag::ElementEnd,
            DeadPropertyTag::ElementEnd,
            start(ORDER, apple),
            text("3"),
            DeadPropertyTag::ElementEnd,
            start(COLOR, Some("xmlns=\"urn:example\"")),
            text("blue"),
            DeadPropertyTag::ElementEnd,
        ]);
        let (kept, found) = AppleCalendar::take(&record);
        assert_eq!(found.color.as_deref(), Some("#FF0000FF"));
        assert_eq!(found.order.as_deref(), Some("3"));
        assert_eq!(
            kept.0,
            record.0[3..8]
                .iter()
                .chain(&record.0[11..])
                .cloned()
                .collect::<Vec<_>>()
        );
        let plain = DeadPropertyRecord(record.0[3..8].to_vec());
        assert!(matches!(AppleCalendar::take(&plain).0, Cow::Borrowed(_)));
    }
}
