/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use store::rkyv;

#[derive(Debug, Clone, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
#[rkyv(crate = rkyv)]
pub(crate) struct Principal {
    pub(crate) id: u32,
    pub(crate) typ: PrincipalType,
    pub(crate) name: String,
    pub(crate) data: Vec<PrincipalData>,
}

#[derive(Debug, Clone, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
#[rkyv(crate = rkyv)]
pub(crate) enum PrincipalData {
    Password(String),
    Tenant(u32),
    MemberOf(u32),
    Role(u32),
    List(u32),
    Permission { permission_id: u32, grant: bool },
    DiskQuota(u64),
    DirectoryQuota { quota: u32, typ: PrincipalType },
    ObjectQuota { quota: u32, typ: ObjectType },
    Description(String),
    PrimaryEmail(String),
    EmailAlias(String),
    Picture(String),
    ExternalMember(String),
    Url(String),
    Locale(String),
    AppPassword(String),
    OtpAuth(String),
}

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
#[rkyv(crate = rkyv)]
pub(crate) enum PrincipalType {
    Individual = 0,
    Group = 1,
    Resource = 2,
    Location = 3,
    List = 5,
    Other = 6,
    Domain = 7,
    Tenant = 8,
    Role = 9,
    ApiKey = 10,
    OauthClient = 11,
}

impl PrincipalType {
    pub(crate) const fn from_u8(value: u8) -> Option<Self> {
        Some(match value {
            0 => PrincipalType::Individual,
            1 => PrincipalType::Group,
            2 => PrincipalType::Resource,
            3 => PrincipalType::Location,
            5 => PrincipalType::List,
            6 => PrincipalType::Other,
            7 => PrincipalType::Domain,
            8 => PrincipalType::Tenant,
            9 => PrincipalType::Role,
            10 => PrincipalType::ApiKey,
            11 => PrincipalType::OauthClient,
            _ => return None,
        })
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            PrincipalType::Individual => "individual",
            PrincipalType::Group => "group",
            PrincipalType::Resource => "resource",
            PrincipalType::Location => "location",
            PrincipalType::List => "mailing list",
            PrincipalType::Other => "other",
            PrincipalType::Domain => "domain",
            PrincipalType::Tenant => "tenant",
            PrincipalType::Role => "role",
            PrincipalType::ApiKey => "API key",
            PrincipalType::OauthClient => "OAuth client",
        }
    }

    pub(crate) const fn is_account(self) -> bool {
        matches!(
            self,
            PrincipalType::Individual
                | PrincipalType::Group
                | PrincipalType::Resource
                | PrincipalType::Location
                | PrincipalType::Other
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
#[rkyv(crate = rkyv)]
#[repr(u8)]
pub(crate) enum ObjectType {
    Email = 0,
    Mailbox = 1,
    Thread = 2,
    Identity = 3,
    EmailSubmission = 4,
    SieveScript = 5,
    PushSubscription = 6,
    Principal = 7,
    Calendar = 8,
    CalendarEvent = 9,
    AddressBook = 10,
    ContactCard = 11,
    FileNode = 12,
    CalendarEventNotification = 13,
    None = 14,
}

impl Principal {
    pub(crate) fn tenant(&self) -> Option<u32> {
        self.data.iter().find_map(|item| match item {
            PrincipalData::Tenant(tenant) => Some(*tenant),
            _ => None,
        })
    }

    pub(crate) fn description(&self) -> Option<&str> {
        self.data.iter().find_map(|item| match item {
            PrincipalData::Description(text) if !text.is_empty() => Some(text.as_str()),
            _ => None,
        })
    }

    pub(crate) fn emails(&self) -> impl Iterator<Item = &str> {
        let primary = self.data.iter().filter_map(|item| match item {
            PrincipalData::PrimaryEmail(email) => Some(email.as_str()),
            _ => None,
        });
        primary.chain(self.data.iter().filter_map(|item| match item {
            PrincipalData::EmailAlias(email) => Some(email.as_str()),
            _ => None,
        }))
    }
}
