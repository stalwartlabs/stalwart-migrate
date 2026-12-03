use serde_json::{Map, Value};

use super::{is_set_secret, object, string};
use crate::{
    engine::{Flow, TYPE_KEY, Walker},
    prompts::PromptId,
    report::DropReason,
    transform::Transform,
};

const NO_AUTH: &str = "None";

fn non_empty(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str).filter(|v| !v.is_empty())
}

pub(super) fn fdb_cluster_forward(
    w: &mut Walker,
    src: &mut Map<String, Value>,
    out: &mut Map<String, Value>,
) -> Flow {
    let file = src.remove("clusterFile");
    let path = match non_empty(file.as_ref()) {
        Some(path) => {
            w.transformed(
                Transform::FdbCluster,
                "cluster",
                "cluster file mapped to File",
            );
            string(path)
        }
        None => Value::Null,
    };
    out.insert(
        "cluster".into(),
        object([(TYPE_KEY, string("File")), ("path", path)]),
    );
    Flow::Keep
}

pub(super) fn fdb_cluster_reverse(
    w: &mut Walker,
    src: &mut Map<String, Value>,
    out: &mut Map<String, Value>,
) -> Flow {
    let Some(Value::Object(mut cluster)) = src.remove("cluster") else {
        return Flow::Keep;
    };
    match cluster.get(TYPE_KEY).and_then(Value::as_str) {
        Some("File") => {
            if let Some(path) = cluster.remove("path").filter(|path| !path.is_null()) {
                out.insert("clusterFile".into(), path);
            }
        }
        _ => w.dropped(
            "cluster",
            DropReason::NoEquivalent,
            Some(&Value::Object(cluster)),
        ),
    }
    Flow::Keep
}

pub(super) fn relay_auth_forward(
    w: &mut Walker,
    src: &mut Map<String, Value>,
    out: &mut Map<String, Value>,
) -> Flow {
    let username = src.remove("authUsername");
    let secret = src.remove("authSecret");
    let auth = match (non_empty(username.as_ref()), is_set_secret(secret.as_ref())) {
        (Some(name), true) => {
            w.transformed(
                Transform::RelayAuth,
                "auth",
                "username and secret mapped to Basic",
            );
            object([
                (TYPE_KEY, string("Basic")),
                ("username", string(name)),
                ("secret", secret.unwrap_or_default()),
            ])
        }
        (Some(_), false) => {
            w.dropped("authUsername", DropReason::NoEquivalent, username.as_ref());
            object([(TYPE_KEY, string(NO_AUTH))])
        }
        (None, true) => {
            w.dropped("authSecret", DropReason::NoEquivalent, secret.as_ref());
            object([(TYPE_KEY, string(NO_AUTH))])
        }
        (None, false) => object([(TYPE_KEY, string(NO_AUTH))]),
    };
    out.insert("auth".into(), auth);
    Flow::Keep
}

pub(super) fn relay_auth_reverse(
    w: &mut Walker,
    src: &mut Map<String, Value>,
    out: &mut Map<String, Value>,
) -> Flow {
    let Some(Value::Object(mut auth)) = src.remove("auth") else {
        return Flow::Keep;
    };
    match auth.get(TYPE_KEY).and_then(Value::as_str) {
        Some("Basic") => {
            if let Some(username) = auth.remove("username") {
                out.insert("authUsername".into(), username);
            }
            if let Some(secret) = auth.remove("secret") {
                out.insert("authSecret".into(), secret);
            }
        }
        Some(NO_AUTH) | None => {}
        Some(_) => w.dropped("auth", DropReason::NoEquivalent, Some(&Value::Object(auth))),
    }
    Flow::Keep
}

pub(super) fn netcup_api_key(
    w: &mut Walker,
    src: &mut Map<String, Value>,
    out: &mut Map<String, Value>,
) -> Flow {
    for name in ["apiKey", "customerNumber", "password"] {
        if let Some(value) = src.remove(name) {
            w.dropped(name, DropReason::NoEquivalent, Some(&value));
        }
    }
    let defaults = w.prompt_defaults(PromptId::NetcupApiKey);
    let context = src
        .get("description")
        .map(|v| vec![("description".into(), v.clone())])
        .unwrap_or_default();
    let answer = w.ask(PromptId::NetcupApiKey, defaults, context);
    out.insert(
        "apiKey".into(),
        object([
            (TYPE_KEY, string("Value")),
            ("secret", string(answer.str("api_key").unwrap_or_default())),
        ]),
    );
    w.transformed(
        Transform::NetcupApiKey,
        "apiKey",
        "CloudDNS API key set as answered",
    );
    Flow::Keep
}
