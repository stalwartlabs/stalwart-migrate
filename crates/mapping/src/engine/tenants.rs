use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{Map, Value};

use super::{Direction, Edition, Outcome, Session, walk::TYPE_KEY};
use crate::{
    ids::{Instance, JmapId},
    report::{Change, TENANT_ADMIN, TENANT_CLIENT, TENANT_LIMIT},
    schema::Schema,
    transform::{AUTHENTICATION_OBJECT, DISABLED, ENABLED, PERMISSION_ENUM, RoleKind},
};

const MEMBER_TENANT: &str = "memberTenantId";
const ROLES: &str = "roles";
const ROLE_IDS: &str = "roleIds";
const PERMISSIONS: &str = "permissions";
const INHERIT: &str = "Inherit";
const MERGE: &str = "Merge";
const REPLACE: &str = "Replace";
const ADMIN: &str = "Admin";
const USER: &str = "User";
const CUSTOM: &str = "Custom";

#[derive(Clone)]
struct Bits(Box<[u64]>);

impl Bits {
    fn new(len: usize) -> Self {
        Bits(vec![0; len.div_ceil(64)].into_boxed_slice())
    }

    fn set(&mut self, bit: usize) {
        if let Some(word) = self.0.get_mut(bit / 64) {
            *word |= 1 << (bit % 64);
        }
    }

    fn has(&self, bit: usize) -> bool {
        self.0
            .get(bit / 64)
            .is_some_and(|word| word & (1 << (bit % 64)) != 0)
    }

    fn union(&mut self, other: &Bits) {
        for (word, other) in self.0.iter_mut().zip(&other.0) {
            *word |= other;
        }
    }

    fn intersect(&mut self, other: &Bits) {
        for (word, other) in self.0.iter_mut().zip(&other.0) {
            *word &= other;
        }
    }

    fn subtract(&mut self, other: &Bits) {
        for (word, other) in self.0.iter_mut().zip(&other.0) {
            *word &= !other;
        }
    }

    fn is_empty(&self) -> bool {
        self.0.iter().all(|word| *word == 0)
    }
}

struct Grants {
    enabled: Bits,
    disabled: Bits,
}

struct Access<'v> {
    names: &'v [Box<str>],
    index: FxHashMap<&'v str, usize>,
    roles: FxHashMap<u64, &'v Value>,
    authentication: Option<&'v Value>,
}

impl<'v> Access<'v> {
    fn new(schema: &'v Schema, outcome: &'v Outcome) -> Option<Self> {
        let names = &*schema.enum_def(PERMISSION_ENUM)?.values;
        Some(Access {
            names,
            index: names.iter().enumerate().map(|(i, n)| (&**n, i)).collect(),
            roles: outcome
                .objects
                .iter()
                .filter(|object| &*object.key.object == "x:Role")
                .filter_map(|object| match object.key.instance {
                    Instance::Id(id) => Some((id, &object.value)),
                    _ => None,
                })
                .collect(),
            authentication: outcome
                .objects
                .iter()
                .find(|object| &*object.key.object == AUTHENTICATION_OBJECT)
                .map(|object| &object.value),
        })
    }

    fn defaults(&self, kind: RoleKind) -> Bits {
        let mut bits = Bits::new(self.names.len());
        for (bit, name) in self.names.iter().enumerate() {
            if kind.holds(name) {
                bits.set(bit);
            }
        }
        bits
    }

    fn add(&self, bits: &mut Bits, list: Option<&Value>) {
        for name in list
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(Map::keys)
        {
            if let Some(bit) = self.index.get(name.as_str()) {
                bits.set(*bit);
            }
        }
    }

    fn grants(&self, holder: &Value, default: RoleKind) -> Grants {
        let mut grants = Grants {
            enabled: Bits::new(self.names.len()),
            disabled: Bits::new(self.names.len()),
        };
        let permissions = holder.get(PERMISSIONS);
        if let Some(list) = permissions {
            self.add(&mut grants.enabled, list.get(ENABLED));
            self.add(&mut grants.disabled, list.get(DISABLED));
        }
        if variant(permissions) == Some(REPLACE) {
            return grants;
        }
        let roles = holder.get(ROLES);
        let ids = if variant(roles) == Some(CUSTOM) {
            roles.and_then(|roles| roles.get(ROLE_IDS))
        } else {
            let list = self
                .authentication
                .and_then(|value| value.get(default.list()));
            if list.is_none() {
                grants.enabled.union(&self.defaults(default));
                if default == RoleKind::Tenant {
                    grants.enabled.union(&self.defaults(RoleKind::User));
                }
            }
            list
        };
        let mut queue: Vec<u64> = references(ids).collect();
        let mut seen: FxHashSet<u64> = FxHashSet::default();
        while let Some(id) = queue.pop() {
            if let Some(role) = self.roles.get(&id)
                && seen.insert(id)
            {
                self.add(&mut grants.enabled, role.get(ENABLED));
                self.add(&mut grants.disabled, role.get(DISABLED));
                queue.extend(references(role.get(ROLE_IDS)));
            }
        }
        grants
    }
}

fn variant(value: Option<&Value>) -> Option<&str> {
    value?.get(TYPE_KEY)?.as_str()
}

fn references(ids: Option<&Value>) -> impl Iterator<Item = u64> {
    ids.and_then(Value::as_object)
        .into_iter()
        .flat_map(Map::keys)
        .filter_map(|id| JmapId::parse(id).map(|id| id.0))
}

fn member_tenant(value: &Value) -> Option<u64> {
    value
        .get(MEMBER_TENANT)
        .and_then(Value::as_str)
        .and_then(JmapId::parse)
        .map(|id| id.0)
}

struct Edit {
    position: usize,
    admin: bool,
    excess: Vec<String>,
    name: String,
}

pub(super) fn dissolve(session: &Session, outcome: &mut Outcome) {
    if session.direction != Direction::Forward || session.edition != Edition::Oss {
        return;
    }
    for edit in account_edits(session.target, outcome) {
        let Some(object) = outcome.objects.get_mut(edit.position) else {
            continue;
        };
        let Value::Object(account) = &mut object.value else {
            continue;
        };
        if edit.admin {
            account.insert(
                ROLES.into(),
                Value::Object(Map::from_iter([(TYPE_KEY.into(), USER.into())])),
            );
            outcome.report.push(
                &object.source,
                ROLES,
                Change::Transformed {
                    transform: TENANT_ADMIN,
                    detail: format!(
                        "{} administered a tenant, which the open source edition does not have, and is now a regular user because v1 would make it an administrator of the whole server",
                        edit.name
                    ),
                },
            );
        }
        if !edit.excess.is_empty() {
            outcome.report.push(
                &object.source,
                PERMISSIONS,
                Change::Transformed {
                    transform: TENANT_LIMIT,
                    detail: format!(
                        "{} belonged to a tenant, which the open source edition does not have, and is now denied what the tenant limited or what would apply to the whole server: {}",
                        edit.name,
                        edit.excess.join(", ")
                    ),
                },
            );
            deny(account, edit.excess);
        }
    }
    for object in &outcome.objects {
        if &*object.key.object == "x:OAuthClient" && member_tenant(&object.value).is_some() {
            outcome.report.push(
                &object.source,
                MEMBER_TENANT,
                Change::Transformed {
                    transform: TENANT_CLIENT,
                    detail: "only accounts of its tenant could use this client; the open source edition has no tenants, so every account can now sign in through it with that account's own permissions".into(),
                },
            );
        }
    }
}

fn account_edits(schema: &Schema, outcome: &Outcome) -> Vec<Edit> {
    let Some(access) = Access::new(schema, outcome) else {
        return Vec::new();
    };
    let user = access.defaults(RoleKind::User);
    let by_id = |name: &str| -> FxHashMap<u64, &Value> {
        outcome
            .objects
            .iter()
            .filter(|object| &*object.key.object == name)
            .filter_map(|object| match object.key.instance {
                Instance::Id(id) => Some((id, &object.value)),
                _ => None,
            })
            .collect()
    };
    let tenants = by_id("x:Tenant");
    let domains = by_id("x:Domain");
    let mut allowed: FxHashMap<u64, Bits> = FxHashMap::default();
    let mut edits = Vec::new();
    for (position, object) in outcome.objects.iter().enumerate() {
        if &*object.key.object != "x:Account" {
            continue;
        }
        let Some(tenant) = member_tenant(&object.value) else {
            continue;
        };
        let allowed = allowed.entry(tenant).or_insert_with(|| {
            let mut allowed = user.clone();
            if let Some(tenant) = tenants.get(&tenant) {
                let ceiling = access.grants(tenant, RoleKind::Tenant);
                allowed.intersect(&ceiling.enabled);
                allowed.subtract(&ceiling.disabled);
            }
            allowed
        });
        let is_user = variant(Some(&object.value)) == Some(USER);
        let default = if is_user {
            RoleKind::User
        } else {
            RoleKind::Group
        };
        let Grants {
            enabled: mut excess,
            disabled,
        } = access.grants(&object.value, default);
        excess.subtract(&disabled);
        excess.subtract(allowed);
        let admin = is_user && variant(object.value.get(ROLES)) == Some(ADMIN);
        if !admin && excess.is_empty() {
            continue;
        }
        let local = text(&object.value, "name").unwrap_or_default();
        let name = reference(&object.value, "domainId")
            .and_then(|domain| domains.get(&domain))
            .and_then(|domain| text(domain, "name"))
            .map_or_else(|| local.to_string(), |domain| format!("{local}@{domain}"));
        edits.push(Edit {
            position,
            admin,
            excess: access
                .names
                .iter()
                .enumerate()
                .filter(|(bit, _)| excess.has(*bit))
                .map(|(_, name)| name.to_string())
                .collect(),
            name,
        });
    }
    edits
}

fn text<'v>(value: &'v Value, property: &str) -> Option<&'v str> {
    value.get(property).and_then(Value::as_str)
}

fn reference(value: &Value, property: &str) -> Option<u64> {
    text(value, property).and_then(JmapId::parse).map(|id| id.0)
}

fn deny(account: &mut Map<String, Value>, excess: Vec<String>) {
    let permissions = account
        .entry(PERMISSIONS)
        .or_insert_with(|| Value::Object(Map::new()));
    if !permissions.is_object() {
        *permissions = Value::Object(Map::new());
    }
    let Value::Object(permissions) = permissions else {
        return;
    };
    if matches!(
        permissions.get(TYPE_KEY).and_then(Value::as_str),
        None | Some(INHERIT)
    ) {
        permissions.insert(TYPE_KEY.into(), MERGE.into());
        permissions.insert(ENABLED.into(), Value::Object(Map::new()));
    }
    let denied = permissions
        .entry(DISABLED)
        .or_insert_with(|| Value::Object(Map::new()));
    if let Value::Object(denied) = denied {
        denied.extend(excess.into_iter().map(|name| (name, Value::Bool(true))));
    }
}
