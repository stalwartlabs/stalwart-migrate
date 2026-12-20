/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use serde_json::Map as JsonMap;

use super::*;
use crate::{
    directory::testkit::{directory, email, principal},
    permissions::V015Permission,
    principal::{Principal, PrincipalData},
};

fn convert_all(directory: &Directory) -> Records {
    convert(Inputs {
        directory,
        encryption: &FxHashMap::default(),
        blob_store: &BlobStore::Default,
        export: &Export::default(),
        default_domain: Some("example.org"),
    })
    .expect("convert")
}

fn page(records: &Records, object_type: ObjectType) -> Vec<RegistryRecord> {
    records.page(object_type.as_str(), None, 10).expect("page")
}

fn record(records: &Records, object_type: ObjectType, id: u32) -> Value {
    records
        .page(object_type.as_str(), None, usize::MAX)
        .expect("page")
        .into_iter()
        .find(|record| record.key.id == RegistryId::Id(u64::from(id)))
        .map(|record| record.json)
        .unwrap_or_else(|| panic!("no {} {id}", object_type.as_str()))
}

fn messages(records: &Records, id: u32) -> Vec<&str> {
    records
        .issues
        .iter()
        .filter(|issue| {
            matches!(&issue.subject, Subject::Registry(key) if key.id == RegistryId::Id(u64::from(id)))
        })
        .map(|issue| &*issue.message)
        .collect()
}

fn domain() -> Principal {
    principal(0, PrincipalType::Domain, "example.org", vec![])
}

fn key(id: u32) -> String {
    Id::from(id).to_string()
}

// The password hash and the TOTP secret are kept; app passwords are dropped without printing them
#[test]
fn users_keep_their_password_and_totp() {
    let hash = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA";
    let otp = "otpauth://totp/x?secret=GEZDGNBVGY3TQOJQ";
    let directory = directory(
        vec![
            domain(),
            principal(
                1,
                PrincipalType::Individual,
                "alice",
                vec![
                    PrincipalData::Password("$app$phone$SECRET1".into()),
                    PrincipalData::AppPassword("$app$tablet$SECRET2".into()),
                    PrincipalData::Password(hash.into()),
                    PrincipalData::OtpAuth(otp.into()),
                    PrincipalData::DiskQuota(1000),
                    email("a.lice@example.org"),
                ],
            ),
            principal(2, PrincipalType::Group, "staff@example.org", vec![]),
        ],
        &[(1, 2, PrincipalType::Group), (1, 99, PrincipalType::Group)],
    );
    let records = convert_all(&directory);
    let alice = record(&records, ObjectType::Account, 1);
    assert_eq!(alice["name"], "alice");
    assert_eq!(alice["domainId"], key(0));
    assert_eq!(alice["credentials"]["0"]["secret"], hash);
    assert_eq!(alice["credentials"]["0"]["otpAuth"], otp);
    assert!(alice["credentials"]["1"].is_null());
    assert_eq!(alice["quotas"], json!({"maxDiskQuota": 1000}));
    assert_eq!(alice["aliases"]["0"]["name"], "a.lice");
    assert_eq!(alice["memberGroupIds"], json!({(key(2)): true}));
    let messages = messages(&records, 1);
    assert!(
        messages
            .iter()
            .any(|message| message.starts_with("2 application password(s)"))
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("membership of 99"))
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("became alice@example.org"))
    );
    assert!(messages.iter().all(|message| !message.contains("SECRET")));
}

// An account without a role grants only its own permissions, and custom roles come with the v1 default roles
#[test]
fn roles_do_not_widen() {
    let directory = directory(
        vec![
            domain(),
            principal(1, PrincipalType::Individual, "none@example.org", vec![]),
            principal(2, PrincipalType::Individual, "user@example.org", vec![]),
            principal(3, PrincipalType::Individual, "root@example.org", vec![]),
            principal(4, PrincipalType::Individual, "help@example.org", vec![]),
            principal(
                5,
                PrincipalType::Role,
                "helpdesk",
                vec![PrincipalData::Permission {
                    permission_id: 0,
                    grant: true,
                }],
            ),
        ],
        &[
            (2, u32::MAX - 2, PrincipalType::Role),
            (3, u32::MAX, PrincipalType::Role),
            (4, 5, PrincipalType::Role),
            (4, 98, PrincipalType::Role),
        ],
    );
    let records = convert_all(&directory);
    let account = |id| record(&records, ObjectType::Account, id);
    let none = account(1);
    assert_eq!(none["permissions"]["@type"], "Replace");
    assert!(
        none["permissions"]["enabledPermissions"]
            .as_object()
            .is_none_or(JsonMap::is_empty)
    );
    assert_eq!(account(2)["roles"]["@type"], "User");
    assert_eq!(account(2)["permissions"]["@type"], "Inherit");
    assert_eq!(account(3)["roles"]["@type"], "Admin");
    assert_eq!(account(4)["roles"]["@type"], "Custom");
    assert_eq!(account(4)["roles"]["roleIds"], json!({(key(5)): true}));
    assert!(
        messages(&records, 4)
            .iter()
            .any(|message| message.contains("role 98"))
    );
    let role = record(&records, ObjectType::Role, 5);
    assert_eq!(role["enabledPermissions"], json!({"impersonate": true}));
    assert_eq!(page(&records, ObjectType::Role).len(), 5);
    let defaults = page(&records, ObjectType::Authentication);
    let [defaults] = defaults.as_slice() else {
        panic!("{defaults:?}");
    };
    for name in [
        "defaultUserRoleIds",
        "defaultGroupRoleIds",
        "defaultTenantRoleIds",
        "defaultAdminRoleIds",
    ] {
        assert!(defaults.json[name].is_object(), "{name}");
    }
}

// Lists deliver to the same addresses as in v0.15, and API keys are dropped by name
#[test]
fn lists_and_api_keys() {
    let directory = directory(
        vec![
            domain(),
            principal(
                1,
                PrincipalType::Individual,
                "a@example.org",
                vec![email("a@example.org")],
            ),
            principal(2, PrincipalType::Individual, "b@example.org", vec![]),
            principal(
                3,
                PrincipalType::List,
                "all@example.org",
                vec![PrincipalData::ExternalMember("c@example.net".into())],
            ),
            principal(
                4,
                PrincipalType::ApiKey,
                "backup",
                vec![PrincipalData::Password("SECRET".into())],
            ),
        ],
        &[(1, 3, PrincipalType::List), (2, 3, PrincipalType::List)],
    );
    let records = convert_all(&directory);
    let list = record(&records, ObjectType::MailingList, 3);
    assert_eq!(
        list["recipients"],
        json!({"a@example.org": true, "c@example.net": true})
    );
    assert_eq!(messages(&records, 3).len(), 1);
    let [api_key] = messages(&records, 4)[..] else {
        panic!("{:?}", records.issues);
    };
    assert!(api_key.contains("backup") && !api_key.contains("SECRET"));
}

// Converting the same directory twice gives the same records, so an idle run writes nothing
#[test]
fn conversion_is_deterministic() {
    let build = || {
        directory(
            (1..40)
                .map(|id| {
                    principal(
                        id,
                        PrincipalType::Individual,
                        &format!("user{id}"),
                        vec![email(&format!("user{id}@d{}.example.org", id % 7))],
                    )
                })
                .collect(),
            &[],
        )
    };
    let (first, second) = (convert_all(&build()), convert_all(&build()));
    assert_eq!(first.objects, second.objects);
    assert_eq!(first.issues, second.issues);
}

fn permission(permission: V015Permission, grant: bool) -> PrincipalData {
    PrincipalData::Permission {
        permission_id: permission as u32,
        grant,
    }
}

// Denials that v1 cannot express name the account, and the ones it can are kept: no mail for a group without email-receive, no server actions without one of the v0.15 rights behind them
#[test]
fn denials_are_kept_or_reported() {
    const USER: u32 = u32::MAX - 2;
    let role = PrincipalType::Role;
    let directory = directory(
        vec![
            domain(),
            principal(1, PrincipalType::Individual, "plain@example.org", vec![]),
            principal(
                2,
                PrincipalType::Individual,
                "denied@example.org",
                vec![permission(V015Permission::AuthenticateOauth, false)],
            ),
            principal(3, PrincipalType::Individual, "byrole@example.org", vec![]),
            principal(
                4,
                role,
                "no oauth",
                vec![
                    permission(V015Permission::Authenticate, true),
                    permission(V015Permission::AuthenticateOauth, false),
                ],
            ),
            principal(5, PrincipalType::Group, "open@example.org", vec![]),
            principal(6, PrincipalType::Group, "bare@example.org", vec![]),
            principal(
                7,
                PrincipalType::Group,
                "closed@example.org",
                vec![permission(V015Permission::EmailReceive, false)],
            ),
            principal(
                8,
                role,
                "updates",
                vec![permission(V015Permission::WebadminUpdate, true)],
            ),
            principal(
                9,
                PrincipalType::Individual,
                "noupdates@example.org",
                vec![permission(V015Permission::WebadminUpdate, false)],
            ),
        ],
        &[
            (1, USER, role),
            (2, USER, role),
            (3, 4, role),
            (5, USER, role),
            (7, USER, role),
            (9, USER, role),
            (9, 8, role),
        ],
    );
    let records = convert_all(&directory);
    for (id, name) in [
        (1, None),
        (2, Some("denied@example.org")),
        (3, Some("byrole@example.org")),
    ] {
        let reported = messages(&records, id).into_iter().find(|message| {
            message.contains("was not allowed authenticate-oauth")
                && name.is_some_and(|name| message.contains(name))
        });
        assert_eq!(reported.is_some(), name.is_some(), "{id}");
    }
    let permissions = |id| record(&records, ObjectType::Account, id)["permissions"].clone();
    assert_eq!(permissions(5)["@type"], "Inherit");
    for id in [6, 7] {
        assert_eq!(
            permissions(id)["disabledPermissions"],
            json!({"emailReceive": true}),
            "{id}"
        );
        assert!(
            messages(&records, id)
                .iter()
                .any(|message| message.contains("did not hold email-receive"))
        );
    }
    assert_eq!(
        permissions(9)["disabledPermissions"],
        json!({"actionUpdateApps": true, "sysActionCreate": true})
    );
}

// A tenant's accounts keep the roles of the server through references that the mapping turns into copies, and a tenant administrator is marked as such
#[test]
fn tenant_accounts_keep_their_role_references() {
    let role = PrincipalType::Role;
    let member = || vec![PrincipalData::Tenant(1)];
    let directory = directory(
        vec![
            domain(),
            principal(1, PrincipalType::Tenant, "acme", vec![]),
            principal(2, PrincipalType::Individual, "boss@example.org", member()),
            principal(3, PrincipalType::Individual, "root@example.org", member()),
            principal(4, PrincipalType::Individual, "help@example.org", member()),
            principal(5, role, "helpdesk", vec![]),
        ],
        &[
            (2, u32::MAX - 1, role),
            (3, u32::MAX, role),
            (4, 5, role),
            (4, u32::MAX - 2, role),
        ],
    );
    let records = convert_all(&directory);
    let roles = |id| record(&records, ObjectType::Account, id)["roles"].clone();
    assert_eq!(roles(2), json!({"@type": "Admin"}));
    assert_eq!(
        roles(3)["roleIds"],
        json!({(key(0x3fff_fff0)): true, (key(0x3fff_fff3)): true})
    );
    assert_eq!(
        roles(4)["roleIds"],
        json!({(key(5)): true, (key(0x3fff_fff0)): true})
    );
    assert_eq!(
        record(&records, ObjectType::Account, 2)["memberTenantId"],
        json!(key(1))
    );
}

// Rights that a v0.15 tenant held back from an account stay denied, whether they come from the account or from a role
#[test]
fn rights_blocked_by_the_tenant_stay_denied() {
    const USER: u32 = u32::MAX - 2;
    const TENANT_ADMIN: u32 = u32::MAX - 1;
    let role = PrincipalType::Role;
    let grants = || {
        vec![
            permission(V015Permission::SettingsList, true),
            permission(V015Permission::SettingsUpdate, true),
            permission(V015Permission::DomainList, true),
        ]
    };
    let member = |extra: Vec<PrincipalData>| {
        let mut data = vec![PrincipalData::Tenant(1)];
        data.extend(extra);
        data
    };
    let person = PrincipalType::Individual;
    let directory = directory(
        vec![
            domain(),
            principal(1, PrincipalType::Tenant, "acme", vec![]),
            principal(2, person, "own@example.org", member(grants())),
            principal(3, person, "power@example.org", member(vec![])),
            principal(4, person, "plain@example.org", member(vec![])),
            principal(5, person, "global@example.org", grants()),
            principal(6, role, "power", grants()),
            principal(
                7,
                person,
                "denied@example.org",
                member(vec![permission(V015Permission::DomainList, false)]),
            ),
            principal(
                8,
                role,
                "domains",
                vec![permission(V015Permission::DomainList, true)],
            ),
        ],
        &[
            (1, TENANT_ADMIN, role),
            (2, USER, role),
            (3, USER, role),
            (3, 6, role),
            (4, USER, role),
            (5, USER, role),
            (7, USER, role),
            (7, 8, role),
        ],
    );
    let records = convert_all(&directory);
    let permissions = |id| record(&records, ObjectType::Account, id)["permissions"].clone();
    for id in [2, 3] {
        let denied = permissions(id)["disabledPermissions"].clone();
        for name in ["sysDnsServerGet", "sysAcmeProviderUpdate"] {
            assert_eq!(denied[name], json!(true), "{id} {name}");
        }
        for name in ["sysDomainGet", "sysDomainQuery"] {
            assert_eq!(denied[name], Value::Null, "{id} {name}");
        }
        assert!(
            messages(&records, id)
                .iter()
                .any(|message| message.contains("its tenant or another role withheld"))
        );
    }
    assert_eq!(
        permissions(7)["disabledPermissions"]["sysDomainQuery"],
        json!(true)
    );
    assert!(
        !messages(&records, 7)
            .iter()
            .any(|message| message.contains("withheld"))
    );
    assert_eq!(permissions(4)["@type"], "Inherit");
    assert_eq!(permissions(5)["disabledPermissions"], json!({}));
}

// Pages continue after the last id without gaps or repeats, and a singleton comes first
#[test]
fn pages_continue_after_the_last_id() {
    let mut records = Records::default();
    for id in [7u64, 1, 9, 3, 4] {
        records
            .insert_json(
                ObjectType::Domain,
                RegistryId::Id(id),
                &json!({"name": format!("d{id}")}),
            )
            .expect("insert");
    }
    records
        .insert_json(ObjectType::Domain, RegistryId::Singleton, &json!({}))
        .expect("insert");
    let ids = |after, limit| -> Vec<Option<u64>> {
        records
            .page(ObjectType::Domain.as_str(), after, limit)
            .expect("page")
            .iter()
            .map(|record| record.key.id.id())
            .collect()
    };
    assert_eq!(ids(None, 3), [None, Some(1), Some(3)]);
    assert_eq!(ids(Some(3), 2), [Some(4), Some(7)]);
    assert_eq!(ids(Some(5), 9), [Some(7), Some(9)]);
    assert!(ids(Some(9), 9).is_empty());
    assert!(ids(Some(u64::MAX), 0).is_empty());
}

// v0.15 ignored what a tenant and its roles deny, so v1 must not enforce it, while denials of rights the tenant never had stay
#[test]
fn ignored_tenant_denials_are_dropped() {
    const USER: u32 = u32::MAX - 2;
    let role = PrincipalType::Role;
    let tenant = PrincipalType::Tenant;
    let directory = directory(
        vec![
            domain(),
            principal(
                1,
                tenant,
                "own",
                vec![
                    permission(V015Permission::ImapAuthenticate, false),
                    permission(V015Permission::DomainList, false),
                ],
            ),
            principal(2, tenant, "byrole", vec![]),
            principal(3, tenant, "nested", vec![]),
            principal(4, tenant, "plain", vec![]),
            principal(
                5,
                role,
                "noimap",
                vec![
                    permission(V015Permission::ImapAuthenticate, false),
                    permission(V015Permission::DomainList, false),
                    permission(V015Permission::IndividualList, true),
                    permission(V015Permission::GroupList, true),
                ],
            ),
            principal(6, role, "outer", vec![]),
            principal(
                7,
                role,
                "harmless",
                vec![permission(V015Permission::DomainList, false)],
            ),
        ],
        &[
            (1, USER, role),
            (2, USER, role),
            (2, 5, role),
            (3, 6, role),
            (4, USER, role),
            (4, 7, role),
            (6, 5, role),
            (6, USER, role),
        ],
    );
    let records = convert_all(&directory);
    let tenant = |id| record(&records, ObjectType::Tenant, id);
    let has = |id, list: &str, name: &str| tenant(id)["permissions"][list][name] == json!(true);
    for id in [1, 2, 3] {
        assert!(!has(id, "disabledPermissions", "imapAuthenticate"), "{id}");
        assert!(has(id, "disabledPermissions", "sysDomainQuery"), "{id}");
        assert!(
            messages(&records, id)
                .iter()
                .any(|message| message.contains("v0.15 ignored")
                    && message.contains("imap-authenticate")
                    && !message.contains("domain-list")),
            "{id}: {:?}",
            messages(&records, id)
        );
    }
    assert_eq!(tenant(1)["permissions"]["@type"], "Merge");
    for id in [2, 3] {
        assert_eq!(tenant(id)["permissions"]["@type"], "Merge", "{id}");
        assert_eq!(
            tenant(id)["roles"]["roleIds"],
            json!({(key(0x3fff_fff0)): true}),
            "{id}"
        );
        assert!(has(id, "enabledPermissions", "sysAccountQuery"), "{id}");
        assert!(!has(id, "enabledPermissions", "sysDomainQuery"), "{id}");
    }
    assert_eq!(tenant(4)["permissions"]["@type"], "Inherit");
    assert!(messages(&records, 4).is_empty());
    let role = record(&records, ObjectType::Role, 5);
    assert_eq!(role["disabledPermissions"]["imapAuthenticate"], json!(true));
}

// Whatever a tenant and its role grant and deny, v1 limits its accounts to exactly the v1 equivalents of what v0.15 did, next to the v1 built-in role
#[test]
fn tenant_ceilings_match_v015() {
    const USER: u32 = u32::MAX - 2;
    let role = PrincipalType::Role;
    let mut seed = 0x9e37_79b9_u32;
    let mut random = |below: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed % below
    };
    let names = |value: &Value| -> FxHashSet<String> {
        value
            .as_object()
            .into_iter()
            .flat_map(JsonMap::keys)
            .cloned()
            .collect()
    };
    for round in 0..200 {
        let mut pick = |grants: u32, denials: u32| -> Vec<PrincipalData> {
            let mut data: Vec<PrincipalData> = Vec::new();
            for (count, grant) in [(grants, true), (denials, false)] {
                data.extend((0..count).map(|_| PrincipalData::Permission {
                    permission_id: random(V015Permission::ALL.len() as u32),
                    grant,
                }));
            }
            data
        };
        let lists = [pick(30, 30), pick(30, 30)];
        let [own, by_role] = lists.clone();
        let mut members = vec![(1, 2, role)];
        if round % 2 == 0 {
            members.push((2, USER, role));
        }
        let directory = directory(
            vec![
                domain(),
                principal(1, PrincipalType::Tenant, "acme", own),
                principal(2, role, "custom", by_role),
            ],
            &members,
        );
        let records = convert_all(&directory);
        let granted: FxHashSet<u32> = lists
            .iter()
            .flatten()
            .filter_map(|item| match item {
                PrincipalData::Permission {
                    permission_id,
                    grant: true,
                } => Some(*permission_id),
                _ => None,
            })
            .collect();
        let in_v015 = crate::permissions::equivalents(|permission| {
            granted.contains(&(permission as u32))
                || (round % 2 == 0 && crate::permissions::BuiltInRole::User.holds(permission))
        });
        let tenant = record(&records, ObjectType::Tenant, 1)["permissions"].clone();
        let held = record(&records, ObjectType::Role, 2);
        let user = record(&records, ObjectType::Role, 0x3fff_fff0);
        let follows = record(&records, ObjectType::Tenant, 1)["roles"]["roleIds"][key(2)] == true;
        let mut enabled = names(&tenant["enabledPermissions"]);
        let mut disabled = names(&tenant["disabledPermissions"]);
        let built_in = if round % 2 == 0 {
            names(&user["enabledPermissions"])
        } else {
            FxHashSet::default()
        };
        if tenant["@type"] != "Replace" {
            enabled.extend(built_in.iter().cloned());
            if follows {
                enabled.extend(names(&held["enabledPermissions"]));
                disabled.extend(names(&held["disabledPermissions"]));
            }
        }
        let allowed: FxHashSet<String> = enabled.difference(&disabled).cloned().collect();
        let expected: FxHashSet<String> = in_v015
            .iter()
            .map(|permission| permission.as_str().to_string())
            .collect();
        assert!(
            allowed
                .iter()
                .all(|name| expected.contains(name) || built_in.contains(name)),
            "round {round}: widened"
        );
        if !follows {
            assert!(expected.is_subset(&allowed), "round {round}: narrowed");
        } else {
            assert!(disabled.is_disjoint(&expected), "round {round}: denied");
        }
    }
}

// v1 refuses system settings that lack the host name or the default domain, so both are written or neither
#[test]
fn system_settings_are_complete_or_left_out() {
    let with_domain = directory(
        vec![
            domain(),
            principal(
                1,
                PrincipalType::Individual,
                "alice@example.org",
                vec![email("alice@example.org")],
            ),
        ],
        &[],
    );
    let without_domain = directory(vec![], &[]);
    let convert = |directory: &Directory, hostname: Option<&str>, default_domain: Option<&str>| {
        let export = Export {
            hostname: hostname.map(Box::from),
            ..Default::default()
        };
        let records = convert(Inputs {
            directory,
            encryption: &FxHashMap::default(),
            blob_store: &BlobStore::Default,
            export: &export,
            default_domain,
        })
        .expect("convert");
        let settings = page(&records, ObjectType::SystemSettings)
            .pop()
            .map(|record| record.json);
        let messages: Vec<Box<str>> = records
            .issues
            .iter()
            .filter(|issue| {
                matches!(&issue.subject, Subject::Registry(key) if &*key.object == "SystemSettings")
            })
            .map(|issue| issue.message.clone())
            .collect();
        (settings, messages)
    };
    let complete = Some(json!({"defaultHostname": "mx.example.org", "defaultDomainId": key(0)}));
    let host = Some("mx.example.org");
    let (settings, messages) = convert(&with_domain, host, Some("example.org"));
    assert_eq!(settings, complete);
    assert!(messages.is_empty(), "{messages:?}");
    let (settings, messages) = convert(&with_domain, host, None);
    assert_eq!(settings, complete);
    assert!(messages[0].contains("example.org, which most addresses use"));
    let (settings, messages) = convert(&with_domain, None, Some("example.org"));
    assert_eq!(settings, None);
    assert!(messages[0].contains("no --v015-export supplied one"));
    let (settings, messages) = convert(&without_domain, host, None);
    assert_eq!(settings, None);
    assert!(messages[0].contains("has no domain"));
    let accented = directory(
        vec![principal(
            0,
            PrincipalType::Domain,
            "bücher.example.org",
            vec![],
        )],
        &[],
    );
    for (directory, typed) in [
        (&with_domain, "Example.ORG"),
        (&accented, "Bücher.example.org"),
        (&accented, "xn--bcher-kva.example.org"),
    ] {
        let (settings, messages) = convert(directory, host, Some(typed));
        assert_eq!(settings, complete, "{typed}");
        assert!(messages.is_empty(), "{typed}: {messages:?}");
        let (settings, messages) = convert(directory, None, Some(typed));
        assert_eq!(settings, None, "{typed}");
        assert!(messages[0].contains("no --v015-export supplied one"));
    }
    let (settings, messages) = convert(&with_domain, None, None);
    assert_eq!(settings, None);
    assert!(messages.is_empty(), "{messages:?}");
}

struct Mapped(FxHashMap<String, Value>);

impl Mapped {
    fn new(records: &Records, edition: mapping::Edition) -> Self {
        let answers = mapping::Answers::parse("").expect("answers");
        let options = mapping::Options {
            edition,
            origin: mapping::Origin::V015 {
                default_domain: None,
            },
            tool_questions: mapping::ToolQuestions::Skip,
            ..mapping::Options::default()
        };
        let inputs = [
            ObjectType::Authentication,
            ObjectType::Role,
            ObjectType::Tenant,
            ObjectType::Domain,
            ObjectType::Account,
        ]
        .into_iter()
        .flat_map(|typ| {
            let page = records.page(typ.as_str(), None, usize::MAX).expect("page");
            page.into_iter().map(move |record| {
                let id = match record.key.id {
                    RegistryId::Singleton => "singleton".to_string(),
                    RegistryId::Id(id) => Id::new(id).to_string(),
                };
                mapping::SourceObject {
                    key: mapping::ObjectKey::parse(&format!("x:{}/{id}", typ.as_str()))
                        .expect("key"),
                    value: record.json,
                }
            })
        })
        .collect();
        let outcome = mapping::Mapping::embedded()
            .expect("mapping")
            .session(mapping::Direction::Forward, &answers, options)
            .convert_all(inputs);
        Mapped(
            outcome
                .objects
                .into_iter()
                .map(|object| (object.key.to_string(), object.value))
                .collect(),
        )
    }

    fn get(&self, object: &str, id: u32) -> &Value {
        self.value(&format!("x:{object}/{}", key(id)))
    }

    fn value(&self, key: &str) -> &Value {
        self.0.get(key).unwrap_or_else(|| panic!("no {key}"))
    }

    fn rights(&self, holder: &Value, default_roles: &str) -> FxHashSet<String> {
        let names = |value: &Value| -> Vec<String> {
            value
                .as_object()
                .map(|names| names.keys().cloned().collect())
                .unwrap_or_default()
        };
        let permissions = &holder["permissions"];
        let mut enabled = names(&permissions["enabledPermissions"]);
        let mut disabled = names(&permissions["disabledPermissions"]);
        let mut roles = match (
            permissions["@type"].as_str(),
            holder["roles"]["@type"].as_str(),
        ) {
            (Some("Replace"), _) => Vec::new(),
            (_, Some("Custom")) => names(&holder["roles"]["roleIds"]),
            _ => names(&self.value("x:Authentication/singleton")[default_roles]),
        };
        while let Some(id) = roles.pop() {
            let role = self.value(&format!("x:Role/{id}"));
            enabled.extend(names(&role["enabledPermissions"]));
            disabled.extend(names(&role["disabledPermissions"]));
            roles.extend(names(&role["roleIds"]));
        }
        let disabled: FxHashSet<String> = disabled.into_iter().collect();
        enabled
            .into_iter()
            .filter(|name| !disabled.contains(name))
            .collect()
    }

    fn ceiling(&self, tenant: u32) -> FxHashSet<String> {
        self.rights(self.get("Tenant", tenant), "defaultTenantRoleIds")
    }

    fn account(&self, account: u32) -> FxHashSet<String> {
        let account = self.get("Account", account);
        let default_roles = if account["roles"]["@type"] == "Admin" {
            "defaultTenantRoleIds"
        } else {
            "defaultUserRoleIds"
        };
        self.rights(account, default_roles)
    }
}

const BUILT_IN_USER: u32 = u32::MAX - 2;
const BUILT_IN_TENANT_ADMIN: u32 = u32::MAX - 1;
const STRICT_ROLE: u32 = 20;
const GUARDED: u32 = 400;

// Tenants 1 to 3 hold a built-in role, 11 to 13 also a custom role with denials that v0.15 ignored; each has a user and a tenant administrator, and one account holds the custom role itself
fn strict_and_plain_tenants() -> Directory {
    let role = PrincipalType::Role;
    let tenant = PrincipalType::Tenant;
    let mut principals = vec![
        domain(),
        principal(
            STRICT_ROLE,
            role,
            "strict",
            vec![
                permission(V015Permission::ImapAuthenticate, false),
                permission(V015Permission::SettingsList, false),
                permission(V015Permission::EmailReceive, true),
            ],
        ),
    ];
    let mut members = Vec::new();
    for (plain, built_in) in [
        (1, BUILT_IN_USER),
        (2, BUILT_IN_TENANT_ADMIN),
        (3, u32::MAX),
    ] {
        let strict = plain + 10;
        members.push((strict, STRICT_ROLE, role));
        for id in [plain, strict] {
            let member = || vec![PrincipalData::Tenant(id)];
            let host = format!("t{id}.example.org");
            members.extend([
                (id, built_in, role),
                (200 + id, BUILT_IN_USER, role),
                (300 + id, BUILT_IN_TENANT_ADMIN, role),
            ]);
            principals.extend([
                principal(id, tenant, &format!("tenant{id}"), vec![]),
                principal(100 + id, PrincipalType::Domain, &host, member()),
                principal(
                    200 + id,
                    PrincipalType::Individual,
                    &format!("user@{host}"),
                    member(),
                ),
                principal(
                    300 + id,
                    PrincipalType::Individual,
                    &format!("chief@{host}"),
                    member(),
                ),
            ]);
        }
    }
    principals.push(principal(
        GUARDED,
        PrincipalType::Individual,
        "guarded@t11.example.org",
        vec![PrincipalData::Tenant(11)],
    ));
    members.extend([(GUARDED, BUILT_IN_USER, role), (GUARDED, STRICT_ROLE, role)]);
    directory(principals, &members)
}

// A role denial that v0.15 ignored costs the accounts of the tenant none of the permissions new in v1, and adds none that apply to the whole server
#[test]
fn ignored_role_denials_keep_the_permissions_new_in_v1() {
    let directory = strict_and_plain_tenants();
    let records = convert_all(&directory);
    let mapped = Mapped::new(&records, mapping::Edition::Enterprise);
    let ceiling = |id| mapped.ceiling(id);
    let denied = [
        "sysAcmeProviderGet",
        "sysAcmeProviderQuery",
        "sysDnsServerGet",
        "sysDnsServerQuery",
    ];
    let only_in_v015 = [
        "actionClassifySpam",
        "sysActionCreate",
        "sysArfExternalReportDestroy",
        "sysArfExternalReportGet",
        "sysArfExternalReportQuery",
        "sysDmarcExternalReportDestroy",
        "sysDmarcExternalReportGet",
        "sysDmarcExternalReportQuery",
        "sysDmarcInternalReportDestroy",
        "sysDmarcInternalReportGet",
        "sysDmarcInternalReportQuery",
        "sysSpamTrainingSampleCreate",
        "sysTlsExternalReportDestroy",
        "sysTlsExternalReportGet",
        "sysTlsExternalReportQuery",
        "sysTlsInternalReportDestroy",
        "sysTlsInternalReportGet",
        "sysTlsInternalReportQuery",
    ];
    let in_v015 = crate::permissions::equivalents(|permission| {
        crate::permissions::BuiltInRole::TenantAdmin.holds(permission)
            || permission == V015Permission::EmailReceive
    });
    for name in only_in_v015 {
        assert!(
            in_v015.iter().any(|permission| permission.as_str() == name),
            "{name}"
        );
    }
    for (id, administrator, denied, extra) in [
        (1, false, &[][..], &[][..]),
        (2, true, &denied, &only_in_v015),
    ] {
        let (plain, strict) = (ceiling(id), ceiling(id + 10));
        let mut wider: Vec<String> = strict.difference(&plain).cloned().collect();
        wider.sort_unstable();
        assert_eq!(wider, extra, "{id}");
        let mut missing: Vec<String> = plain.difference(&strict).cloned().collect();
        missing.sort_unstable();
        assert_eq!(missing, denied, "{id}");
        for (name, expected) in [
            ("imapAuthenticate", true),
            ("calendarBookingPublish", true),
            ("sysPasskeyCreate", true),
            ("sysMailRuleCreate", true),
            ("calendarBookingManageTemplates", administrator),
            ("sysAccountCreate", administrator),
            ("sysTracerQuery", false),
            ("impersonate", false),
        ] {
            assert_eq!(strict.contains(name), expected, "{id} {name}");
        }
    }
    let chief = |id: u32| {
        let ceiling = ceiling(id);
        let mut rights = mapped.account(300 + id);
        rights.retain(|name| ceiling.contains(name));
        rights
    };
    let (plain, strict) = (chief(2), chief(12));
    assert!(plain.contains("sysAccountCreate"));
    assert!(strict.is_subset(&plain), "{:?}", strict.difference(&plain));
    let mut missing: Vec<String> = plain.difference(&strict).cloned().collect();
    missing.sort_unstable();
    assert_eq!(missing, denied);
    let (plain, strict) = (ceiling(3), ceiling(13));
    assert!(strict.is_subset(&plain), "{:?}", strict.difference(&plain));
    for name in [
        "imapAuthenticate",
        "calendarBookingPublish",
        "calendarBookingManageTemplates",
        "sysTracerQuery",
    ] {
        assert!(strict.contains(name), "{name}");
    }
    for name in ["sysBrandingUpdate", "sysExternalPublicKeyCreate"] {
        assert!(plain.contains(name) && !strict.contains(name), "{name}");
    }
}

// A denial of something that nothing else granted to the tenant stays denied next to the permissions new in v1
#[test]
fn effective_tenant_denials_stay_denied() {
    const USER: u32 = u32::MAX - 2;
    let role = PrincipalType::Role;
    let directory = directory(
        vec![
            domain(),
            principal(1, PrincipalType::Tenant, "acme", vec![]),
            principal(
                2,
                role,
                "strict",
                vec![
                    permission(V015Permission::ImapAuthenticate, false),
                    permission(V015Permission::DomainList, false),
                ],
            ),
            principal(3, PrincipalType::Tenant, "narrow", vec![]),
            principal(
                4,
                role,
                "few",
                vec![
                    permission(V015Permission::EmailReceive, true),
                    permission(V015Permission::EmailReceive, false),
                    permission(V015Permission::ImapAuthenticate, false),
                ],
            ),
        ],
        &[(1, USER, role), (1, 2, role), (3, 4, role)],
    );
    let records = convert_all(&directory);
    let mapped = Mapped::new(&records, mapping::Edition::Enterprise);
    let acme = mapped.ceiling(1);
    assert!(acme.contains("calendarBookingPublish"));
    assert!(!acme.contains("sysDomainQuery"));
    let narrow = mapped.ceiling(3);
    assert_eq!(narrow, FxHashSet::from_iter(["emailReceive".to_string()]));
}

// The same role denies to an account what v0.15 denied it, although v0.15 ignored that denial for the tenant that holds the role
#[test]
fn role_denials_of_an_account_stay_effective() {
    let directory = strict_and_plain_tenants();
    let records = convert_all(&directory);
    let mapped = Mapped::new(&records, mapping::Edition::Enterprise);
    let ceiling = mapped.ceiling(11);
    for (account, imap) in [(211, true), (GUARDED, false)] {
        let mut rights = mapped.account(account);
        rights.retain(|name| ceiling.contains(name));
        assert_eq!(rights.contains("imapAuthenticate"), imap, "{account}");
        assert!(rights.contains("emailReceive"), "{account}");
        assert!(rights.contains("calendarBookingPublish"), "{account}");
    }
}

// In the open source edition the accounts of every tenant become regular users, with what v1 gives to users and without what their own role denies
#[test]
fn tenant_accounts_become_regular_users_in_the_open_source_edition() {
    let directory = strict_and_plain_tenants();
    let records = convert_all(&directory);
    let mapped = Mapped::new(&records, mapping::Edition::Oss);
    let defaults: FxHashSet<String> = mapped.get("Role", 0x3fff_fff0)["enabledPermissions"]
        .as_object()
        .map(|names| names.keys().cloned().collect())
        .expect("user role");
    for tenant in [1, 2, 3, 11, 12, 13] {
        for account in [200 + tenant, 300 + tenant] {
            let rights = mapped.account(account);
            assert_eq!(
                mapped.get("Account", account)["roles"]["@type"],
                "User",
                "{account}"
            );
            assert!(
                rights.is_subset(&defaults),
                "{account}: {:?}",
                rights.difference(&defaults)
            );
            for name in ["calendarBookingPublish", "imapAuthenticate"] {
                assert!(rights.contains(name), "{account} {name}");
            }
        }
    }
    let guarded = mapped.account(GUARDED);
    assert!(guarded.is_subset(&defaults));
    assert!(!guarded.contains("imapAuthenticate"));
    assert!(guarded.contains("calendarBookingPublish"));
}
