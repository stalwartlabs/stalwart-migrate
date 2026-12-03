/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs LLC <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::borrow::Cow;

use model::{
    AppleCalendarProperty, CalendarRecord, DeadPropertyRecord, DeadPropertyTag, Explanation,
    IssueKind, Severity, WriteOutcome,
};

use crate::mail::issue;

const OPAQUE_ALPHA: &str = "FF";
const RGB_DIGITS: usize = 6;
const RGBA_DIGITS: usize = 8;
const APPLE_ELEMENTS: usize = 6;

fn apple_color(color: &str) -> Option<String> {
    let hex = color.trim().strip_prefix('#')?;
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut apple = String::with_capacity(RGBA_DIGITS + 1);
    apple.push('#');
    match hex.len() {
        RGB_DIGITS => {
            apple.push_str(&hex.to_ascii_uppercase());
            apple.push_str(OPAQUE_ALPHA);
        }
        RGBA_DIGITS => apple.push_str(&hex.to_ascii_uppercase()),
        _ => return None,
    }
    Some(apple)
}

pub(crate) fn with_apple_properties<'x>(
    record: &'x CalendarRecord,
    owner: u32,
    outcome: &mut WriteOutcome,
) -> Cow<'x, DeadPropertyRecord> {
    let Some(preferences) = record
        .preferences
        .iter()
        .find(|preferences| preferences.account_id == owner)
        .or_else(|| record.preferences.first())
    else {
        return Cow::Borrowed(&record.dead_properties);
    };
    let (mut has_color, mut has_order) = (false, false);
    for tag in &record.dead_properties.0 {
        if let DeadPropertyTag::ElementStart { name, attrs } = tag {
            match AppleCalendarProperty::parse(name, attrs.as_deref()) {
                Some(AppleCalendarProperty::Color) => has_color = true,
                Some(AppleCalendarProperty::Order) => has_order = true,
                None => (),
            }
        }
    }
    let color = preferences
        .color
        .as_deref()
        .filter(|_| !has_color)
        .and_then(apple_color);
    let order =
        (preferences.sort_order != 0 && !has_order).then(|| preferences.sort_order.to_string());
    if color.is_none() && order.is_none() {
        return Cow::Borrowed(&record.dead_properties);
    }
    let mut tags = Vec::with_capacity(record.dead_properties.0.len() + APPLE_ELEMENTS);
    tags.extend_from_slice(&record.dead_properties.0);
    for (property, value) in [
        (AppleCalendarProperty::Color, color),
        (AppleCalendarProperty::Order, order),
    ] {
        if let Some(value) = value {
            tags.extend(property.element(&value));
            outcome.issues.push(
                issue(
                    Severity::Info,
                    IssueKind::Changed,
                    model::Collection::Calendar,
                    record.document_id,
                    format!(
                        "the calendar preferences became the CalDAV property {} {value}",
                        property.label()
                    ),
                )
                .explaining(Explanation::AppleCalendar(preferences.account_id)),
            );
        }
    }
    Cow::Owned(DeadPropertyRecord(tags))
}

#[cfg(test)]
mod tests {
    use model::CalendarPreferencesRecord;

    use super::*;

    fn calendar(
        color: Option<&str>,
        sort_order: u32,
        dead: Vec<DeadPropertyTag>,
    ) -> CalendarRecord {
        CalendarRecord {
            preferences: vec![CalendarPreferencesRecord {
                account_id: 1,
                color: color.map(Into::into),
                sort_order,
                ..Default::default()
            }],
            dead_properties: DeadPropertyRecord(dead),
            ..Default::default()
        }
    }

    // The v1 calendar color and sort order become Apple CalDAV properties unless the calendar already holds them.
    #[test]
    fn preferences_become_apple_properties() {
        let record = calendar(Some("#ff0000"), 7, Vec::new());
        let mut outcome = WriteOutcome::default();
        let restored = with_apple_properties(&record, 1, &mut outcome);
        assert_eq!(outcome.issues.len(), 2);
        let expected = AppleCalendarProperty::Color
            .element("#FF0000FF")
            .into_iter()
            .chain(AppleCalendarProperty::Order.element("7"))
            .collect::<Vec<_>>();
        assert_eq!(restored.0, expected);

        let kept = calendar(
            Some("#ff0000"),
            0,
            AppleCalendarProperty::Color.element("#00FF00FF").to_vec(),
        );
        assert!(matches!(
            with_apple_properties(&kept, 1, &mut outcome),
            Cow::Borrowed(_)
        ));
        assert!(matches!(
            with_apple_properties(&calendar(Some("red"), 0, Vec::new()), 1, &mut outcome),
            Cow::Borrowed(_)
        ));
    }
}
