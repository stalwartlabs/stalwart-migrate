use std::fmt;

use serde_json::Value;

use crate::{answers::Answer, ids::ObjectKey, prompts::PromptId};

#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub prompt: PromptId,
    pub key: Option<ObjectKey>,
    pub defaults: Answer,
    pub context: Vec<(Box<str>, Value)>,
    pub answered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropReason {
    NoEquivalent,
    Enterprise,
    NotInTarget,
    Invalid,
    /// Owned through `accountId` by an account the source does not list.
    Orphaned {
        account: ObjectKey,
    },
    Operator,
    /// The unique key was dropped by the conversion or is absent.
    KeyLost,
    /// Another object, `kept`, converts to the same unique key.
    KeyConflict {
        key: Box<str>,
        kept: ObjectKey,
    },
    /// Merged into `into`, which converts to the same unique key; `original` describes the dropped source.
    Merged {
        key: Box<str>,
        into: ObjectKey,
        original: Box<str>,
    },
}

impl fmt::Display for DropReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DropReason::NoEquivalent => f.write_str("no equivalent in the target version"),
            DropReason::Enterprise => f.write_str("enterprise only, target is open source"),
            DropReason::NotInTarget => f.write_str("not part of the target schema"),
            DropReason::Invalid => f.write_str("invalid value"),
            DropReason::Orphaned { account } => {
                write!(f, "its owner {account} is not listed by the source")
            }
            DropReason::Operator => f.write_str("dropped as answered"),
            DropReason::KeyLost => {
                f.write_str("its unique key is absent or has no equivalent in the target version")
            }
            DropReason::KeyConflict { key, kept } => write!(
                f,
                "{kept} has the same unique key {key} in the target version and is kept"
            ),
            DropReason::Merged {
                key,
                into,
                original,
            } => write!(
                f,
                "merged into {into}, which has the same unique key {key} in the target version; it was {original}"
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Dropped {
        reason: DropReason,
        value: Option<Value>,
    },
    Clamped {
        from: Value,
        to: Value,
    },
    DefaultPinned {
        value: Value,
    },
    DefaultInherited {
        old: Value,
    },
    Transformed {
        transform: &'static str,
        detail: String,
    },
    Unknown,
    ReferenceCleared {
        target: ObjectKey,
    },
    ReferenceOutsideTenant {
        target: ObjectKey,
    },
    ReferenceCopiedIntoTenant {
        target: ObjectKey,
        copy: ObjectKey,
    },
    Dangling {
        target: ObjectKey,
    },
    TenantMismatch {
        target: ObjectKey,
        tenant: ObjectKey,
        target_tenant: Option<ObjectKey>,
    },
    TenantSecret {
        source: SecretSource,
        tenant: ObjectKey,
        is_copy: bool,
    },
    Moved {
        to: Box<str>,
    },
    ReferenceCycle,
    ReferenceDeferred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretSource {
    EnvironmentVariable,
    File,
}

impl SecretSource {
    pub(crate) fn of(fields: &str) -> Option<Self> {
        hashify::map!(fields.as_bytes(), SecretSource,
            "x:SecretKeyEnvironmentVariable" => SecretSource::EnvironmentVariable,
            "x:SecretKeyFile" => SecretSource::File,
        )
        .copied()
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SecretSource::EnvironmentVariable => "an environment variable",
            SecretSource::File => "a file",
        }
    }
}

pub const COUNTER_READ: &str = "counter_read";
pub const WEBUI_CUSTOM_BUNDLE: &str = "webui_custom_bundle";
pub const DISABLED_DOMAIN: &str = "disabled_domain";
pub const RESERVED_URL_PREFIX: &str = "reserved_url_prefix";
pub const ROLE_COPY: &str = "role_copy";
pub const ROLE_COPY_WITHHELD: &str = "role_copy_withheld";
pub const TENANT_ADMIN: &str = "tenant_admin";
pub const TENANT_LIMIT: &str = "tenant_limit";
pub const TENANT_CLIENT: &str = "tenant_client";
const WARNING_TRANSFORMS: &[&str] = &[
    ROLE_COPY_WITHHELD,
    TENANT_ADMIN,
    TENANT_LIMIT,
    TENANT_CLIENT,
    COUNTER_READ,
    WEBUI_CUSTOM_BUNDLE,
    DISABLED_DOMAIN,
    RESERVED_URL_PREFIX,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub key: ObjectKey,
    pub path: Box<str>,
    pub change: Change,
}

impl Entry {
    pub fn level(&self) -> Level {
        match &self.change {
            Change::Dangling { .. }
            | Change::TenantMismatch { .. }
            | Change::TenantSecret { .. } => Level::Error,
            Change::Dropped { .. }
            | Change::Unknown
            | Change::Clamped { .. }
            | Change::ReferenceCleared { .. }
            | Change::ReferenceOutsideTenant { .. } => Level::Warning,
            Change::Transformed { transform, .. } if WARNING_TRANSFORMS.contains(transform) => {
                Level::Warning
            }
            Change::ReferenceCycle => Level::Error,
            Change::ReferenceDeferred => Level::Info,
            Change::DefaultPinned { .. }
            | Change::DefaultInherited { .. }
            | Change::Transformed { .. }
            | Change::Moved { .. }
            | Change::ReferenceCopiedIntoTenant { .. } => Level::Info,
        }
    }
}

impl fmt::Display for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let level = match self.level() {
            Level::Info => "info",
            Level::Warning => "warning",
            Level::Error => "error",
        };
        write!(f, "{level}: {}", self.key)?;
        if !self.path.is_empty() {
            write!(f, " {}", self.path)?;
        }
        let json = |v: &Value| serde_json::to_string(v).unwrap_or_default();
        match &self.change {
            Change::Dropped { reason, value } => {
                write!(f, ": dropped ({reason})")?;
                if let Some(value) = value {
                    write!(f, ", was {}", json(value))?;
                }
                Ok(())
            }
            Change::Clamped { from, to } => write!(f, ": clamped {} to {}", json(from), json(to)),
            Change::DefaultPinned { value } => {
                write!(
                    f,
                    ": v0.16 default {} kept (changed default pinned)",
                    json(value)
                )
            }
            Change::DefaultInherited { old } => {
                write!(
                    f,
                    ": v0.16 default {} replaced by the new default",
                    json(old)
                )
            }
            Change::Transformed { transform, detail } => write!(f, ": {transform}: {detail}"),
            Change::Unknown => write!(f, ": unknown in the source schema, kept as is"),
            Change::ReferenceCleared { target } => {
                write!(f, ": reference to {target} removed (target not migrated)")
            }
            Change::ReferenceCopiedIntoTenant { target, copy } => write!(
                f,
                ": reference to {target} now points at its copy {copy} in the same tenant"
            ),
            Change::ReferenceOutsideTenant { target } => write!(
                f,
                ": reference to {target} removed (it is not in the same tenant, which v1 requires)"
            ),
            Change::Dangling { target } => {
                write!(
                    f,
                    ": references {target}, which is not migrated, and cannot be cleared"
                )
            }
            Change::TenantMismatch {
                target,
                tenant,
                target_tenant,
            } => {
                write!(f, ": references {target}, which is ")?;
                match target_tenant {
                    Some(target_tenant) => write!(f, "in {target_tenant}")?,
                    None => f.write_str("not in any tenant")?,
                }
                write!(
                    f,
                    ", while this object is in {tenant}; v1 requires both in the same tenant, so give them the same tenant in the old server (or remove it from both) and run prepare again"
                )
            }
            Change::TenantSecret {
                source,
                tenant,
                is_copy,
            } => {
                write!(f, ": read from {}, ", source.as_str())?;
                if *is_copy {
                    write!(
                        f,
                        "but objects of {tenant} use this object, so that tenant gets its own copy, and v1 does not allow this on an object of a tenant; enter the value itself in the old server and run prepare again"
                    )
                } else {
                    write!(
                        f,
                        "which v1 does not allow on an object of a tenant ({tenant}); enter the value itself in the old server (or remove the tenant from this object) and run prepare again"
                    )
                }
            }
            Change::Moved { to } => write!(f, ": moved to {to}"),
            Change::ReferenceCycle => {
                write!(f, ": part of a reference cycle that cannot be split")
            }
            Change::ReferenceDeferred => write!(
                f,
                ": written without this reference first, then updated (Outcome::deferred)"
            ),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub entries: Vec<Entry>,
    pub questions: Vec<Question>,
}

impl Report {
    pub fn push(&mut self, key: &ObjectKey, path: &str, change: Change) {
        self.entries.push(Entry {
            key: key.clone(),
            path: path.into(),
            change,
        });
    }

    pub fn unanswered(&self) -> impl Iterator<Item = &Question> {
        self.questions.iter().filter(|q| !q.answered)
    }

    pub fn errors(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|e| e.level() == Level::Error)
    }

    pub(crate) fn add_question(&mut self, question: Question) {
        if !self
            .questions
            .iter()
            .any(|q| q.prompt == question.prompt && q.key == question.key)
        {
            self.questions.push(question);
        }
    }

    pub fn merge(&mut self, other: Report) {
        self.entries.extend(other.entries);
        for question in other.questions {
            self.add_question(question);
        }
    }
}
