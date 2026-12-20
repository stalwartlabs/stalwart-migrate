/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

mod names;
mod roles;
mod table;

use registry::{
    schema::{enums::Permission, structs::PermissionsList},
    types::map::Map,
};
use rustc_hash::FxHashSet;

pub(crate) use names::V015Permission;
pub(crate) use roles::BuiltInRole;
use table::EQUIVALENTS;

#[derive(Debug, Default, Clone)]
pub(crate) struct Grants {
    enabled: FxHashSet<V015Permission>,
    disabled: FxHashSet<V015Permission>,
    unknown: Vec<u32>,
}

#[derive(Debug, Default)]
pub(crate) struct ConvertedGrants {
    pub(crate) list: PermissionsList,
    pub(crate) lost_grants: Vec<&'static str>,
    pub(crate) lost_denials: Vec<&'static str>,
    pub(crate) undenied: Vec<Permission>,
    pub(crate) unknown: Vec<u32>,
}

impl V015Permission {
    fn from_id(id: u32) -> Option<Self> {
        usize::try_from(id)
            .ok()
            .and_then(|id| V015Permission::ALL.get(id))
            .copied()
    }
}

impl Grants {
    pub(crate) fn insert(&mut self, permission_id: u32, grant: bool) {
        match V015Permission::from_id(permission_id) {
            Some(permission) if grant => {
                self.enabled.insert(permission);
            }
            Some(permission) => {
                self.disabled.insert(permission);
            }
            None => self.unknown.push(permission_id),
        }
    }

    pub(crate) fn grants(&self, permission: V015Permission) -> bool {
        self.enabled.contains(&permission)
    }

    pub(crate) fn denies(&self, permission: V015Permission) -> bool {
        self.disabled.contains(&permission)
    }

    pub(crate) fn denials_of(
        &self,
        granted: impl Fn(V015Permission) -> bool,
        held: &FxHashSet<Permission>,
    ) -> Vec<&'static str> {
        let mut names: Vec<&'static str> = self
            .disabled
            .iter()
            .filter(|name| {
                granted(**name) || dependents(**name).any(|permission| held.contains(&permission))
            })
            .map(|name| name.as_str())
            .collect();
        names.sort_unstable();
        names
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.enabled.is_empty() && self.disabled.is_empty() && self.unknown.is_empty()
    }

    pub(crate) fn convert(self) -> ConvertedGrants {
        let Grants {
            enabled,
            disabled,
            mut unknown,
        } = self;
        let mut granted: Vec<Permission> = Vec::new();
        let mut kept: FxHashSet<Permission> = FxHashSet::default();
        let mut denied: Vec<Permission> = Vec::new();
        let mut used: FxHashSet<V015Permission> = FxHashSet::default();
        let mut covered: FxHashSet<V015Permission> = FxHashSet::default();
        for rule in EQUIVALENTS {
            if rule.requires.iter().all(|name| enabled.contains(name)) {
                granted.extend(rule.grants);
                used.extend(rule.requires);
            }
            if rule.requires.iter().any(|name| disabled.contains(name)) {
                denied.extend(rule.grants);
            } else {
                kept.extend(rule.grants);
            }
        }
        for rule in EQUIVALENTS {
            if !rule.grants.iter().any(|name| kept.contains(name)) {
                covered.extend(rule.requires);
            }
        }
        let mut undenied: Vec<Permission> = Vec::new();
        denied.retain(|permission| {
            let keeps = kept.contains(permission);
            if keeps && !undenied.contains(permission) {
                undenied.push(*permission);
            }
            !keeps
        });
        let sorted = |mut permissions: Vec<Permission>| {
            permissions.sort_unstable_by_key(|permission| *permission as u16);
            permissions.dedup();
            Map::new(permissions)
        };
        let lost = |set: &FxHashSet<V015Permission>, handled: &FxHashSet<V015Permission>| {
            let mut names: Vec<&'static str> = set
                .difference(handled)
                .map(|permission| permission.as_str())
                .collect();
            names.sort_unstable();
            names
        };
        unknown.sort_unstable();
        unknown.dedup();
        ConvertedGrants {
            lost_grants: lost(&enabled, &used),
            lost_denials: lost(&disabled, &covered),
            list: PermissionsList {
                enabled_permissions: sorted(granted),
                disabled_permissions: sorted(denied),
            },
            undenied,
            unknown,
        }
    }
}

pub(crate) fn equivalents(granted: impl Fn(V015Permission) -> bool) -> FxHashSet<Permission> {
    EQUIVALENTS
        .iter()
        .filter(|rule| rule.requires.iter().all(|name| granted(*name)))
        .flat_map(|rule| rule.grants)
        .copied()
        .collect()
}

fn dependents(permission: V015Permission) -> impl Iterator<Item = Permission> {
    EQUIVALENTS
        .iter()
        .filter(move |rule| rule.requires.contains(&permission))
        .flat_map(|rule| rule.grants)
        .copied()
}

pub(crate) fn sources(permission: Permission) -> impl Iterator<Item = &'static [V015Permission]> {
    EQUIVALENTS
        .iter()
        .filter(move |rule| rule.grants.contains(&permission))
        .map(|rule| rule.requires)
}

#[cfg(test)]
mod tests {
    use registry::types::EnumImpl;

    use super::*;

    // v0.15 stores permissions by position, so the list must keep the v0.15.5 order and length
    #[test]
    fn permission_ids_follow_v015() {
        for (id, name) in [
            (0, "impersonate"),
            (4, "message-queue-list"),
            (17, "settings-reload"),
        ] {
            assert_eq!(
                V015Permission::from_id(id).map(V015Permission::as_str),
                Some(name)
            );
        }
        assert_eq!(V015Permission::ALL.len(), 266);
    }

    // A v1 permission that stands for several v0.15 ones needs all of them, and one denial is enough to deny it
    #[test]
    fn partial_grants_do_not_widen() {
        for rule in EQUIVALENTS.iter().filter(|rule| rule.requires.len() > 1) {
            for missing in rule.requires {
                let mut grants = Grants::default();
                for permission in rule.requires {
                    grants.insert(*permission as u32, permission != missing);
                }
                let list = grants.convert().list;
                for permission in rule.grants {
                    let elsewhere = EQUIVALENTS.iter().any(|other| {
                        other.grants.contains(permission)
                            && !other.requires.contains(missing)
                            && other
                                .requires
                                .iter()
                                .all(|name| rule.requires.contains(name))
                    });
                    assert!(
                        elsewhere || !list.enabled_permissions.contains(permission),
                        "{} without {}",
                        permission.as_str(),
                        missing.as_str()
                    );
                }
            }
        }
    }

    // Four v0.15 permissions share one in v1, so denying one of them is reported as lost while the others may still apply
    #[test]
    fn partly_denied_permissions_are_reported() {
        let mut grants = Grants::default();
        grants.insert(V015Permission::WebadminUpdate as u32, false);
        grants.insert(V015Permission::EmailSend as u32, false);
        let converted = grants.convert();
        assert_eq!(converted.lost_denials, ["webadmin-update"]);
        assert_eq!(converted.undenied, [Permission::SysActionCreate]);
        assert_eq!(
            converted.list.disabled_permissions.as_slice(),
            [Permission::EmailSend, Permission::ActionUpdateApps]
        );
    }

    // Ids that v0.15.5 does not define are reported and grant nothing
    #[test]
    fn unknown_permissions_are_reported() {
        let mut grants = Grants::default();
        grants.insert(60_000, true);
        grants.insert(60_000, false);
        let converted = grants.convert();
        assert_eq!(converted.unknown, [60_000]);
        assert_eq!(converted.list, PermissionsList::default());
    }
}
