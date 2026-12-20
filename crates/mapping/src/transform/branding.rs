use serde_json::{Map, Value};

use super::{object, string};
use crate::{
    engine::{Flow, TYPE_KEY, Walker},
    report::DropReason,
    transform::Transform,
};

const EMAIL_ALERT: &str = "emailAlert";
const CHANNEL: &str = "channel";
const DISABLED: &str = "Disabled";
const ALERT_EMAIL: &str = "Enabled";
const CHANNEL_EMAIL: &str = "Email";
const LOGO: &str = "logo";
const BRANDING: &str = "branding";

fn retag(value: &mut Value, from: &str, to: &str) {
    if let Some(tag) = value.get_mut(TYPE_KEY)
        && tag.as_str() == Some(from)
    {
        *tag = string(to);
    }
}

pub(super) fn alert_channel_forward(
    src: &mut Map<String, Value>,
    out: &mut Map<String, Value>,
) -> Flow {
    if let Some(mut alert) = src.remove(EMAIL_ALERT) {
        retag(&mut alert, ALERT_EMAIL, CHANNEL_EMAIL);
        out.insert(CHANNEL.into(), alert);
    }
    Flow::Keep
}

pub(super) fn alert_channel_reverse(
    w: &mut Walker,
    src: &mut Map<String, Value>,
    out: &mut Map<String, Value>,
) -> Flow {
    let Some(mut channel) = src.remove(CHANNEL) else {
        return Flow::Keep;
    };
    match channel.get(TYPE_KEY).and_then(Value::as_str) {
        Some(DISABLED) => {}
        Some(CHANNEL_EMAIL) => retag(&mut channel, CHANNEL_EMAIL, ALERT_EMAIL),
        _ => {
            w.dropped(CHANNEL, DropReason::NoEquivalent, Some(&channel));
            channel = object([(TYPE_KEY, string(DISABLED))]);
        }
    }
    out.insert(EMAIL_ALERT.into(), channel);
    Flow::Keep
}

pub(super) fn brand_logo_forward(
    w: &mut Walker,
    src: &mut Map<String, Value>,
    out: &mut Map<String, Value>,
) -> Flow {
    if let Some(logo) = src
        .remove(LOGO)
        .filter(|logo| logo.as_str().is_some_and(|logo| !logo.is_empty()))
    {
        out.insert(BRANDING.into(), object([(LOGO, logo)]));
        w.transformed(Transform::BrandLogo, LOGO, "moved to branding.logo");
    }
    Flow::Keep
}

fn is_unset(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => true,
        Value::Object(members) => members.is_empty(),
        Value::Array(items) => items.is_empty(),
        _ => false,
    }
}

pub(super) fn brand_logo_reverse(
    w: &mut Walker,
    src: &mut Map<String, Value>,
    out: &mut Map<String, Value>,
) -> Flow {
    let Some(Value::Object(mut branding)) = src.remove(BRANDING) else {
        return Flow::Keep;
    };
    if let Some(logo) = branding.remove(LOGO) {
        out.insert(LOGO.into(), logo);
    }
    w.path.push(BRANDING);
    for (name, value) in branding.iter().filter(|(_, value)| !is_unset(value)) {
        w.dropped(name, DropReason::NoEquivalent, Some(value));
    }
    w.path.pop();
    Flow::Keep
}
