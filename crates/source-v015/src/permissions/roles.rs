/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use super::V015Permission;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuiltInRole {
    Admin,
    TenantAdmin,
    User,
}

impl BuiltInRole {
    pub(crate) const fn holds(self, permission: V015Permission) -> bool {
        match self {
            BuiltInRole::Admin => true,
            BuiltInRole::TenantAdmin => is_tenant_admin(permission) || is_user(permission),
            BuiltInRole::User => is_user(permission),
        }
    }
}

const fn is_tenant_admin(permission: V015Permission) -> bool {
    matches!(
        permission,
        V015Permission::MessageQueueList
            | V015Permission::MessageQueueGet
            | V015Permission::MessageQueueUpdate
            | V015Permission::MessageQueueDelete
            | V015Permission::OutgoingReportList
            | V015Permission::OutgoingReportGet
            | V015Permission::OutgoingReportDelete
            | V015Permission::IncomingReportList
            | V015Permission::IncomingReportGet
            | V015Permission::IncomingReportDelete
            | V015Permission::IndividualList
            | V015Permission::IndividualGet
            | V015Permission::IndividualUpdate
            | V015Permission::IndividualDelete
            | V015Permission::IndividualCreate
            | V015Permission::GroupList
            | V015Permission::GroupGet
            | V015Permission::GroupUpdate
            | V015Permission::GroupDelete
            | V015Permission::GroupCreate
            | V015Permission::DomainList
            | V015Permission::DomainGet
            | V015Permission::DomainCreate
            | V015Permission::DomainUpdate
            | V015Permission::DomainDelete
            | V015Permission::MailingListList
            | V015Permission::MailingListGet
            | V015Permission::MailingListCreate
            | V015Permission::MailingListUpdate
            | V015Permission::MailingListDelete
            | V015Permission::RoleList
            | V015Permission::RoleGet
            | V015Permission::RoleCreate
            | V015Permission::RoleUpdate
            | V015Permission::RoleDelete
            | V015Permission::PrincipalList
            | V015Permission::PrincipalGet
            | V015Permission::PrincipalCreate
            | V015Permission::PrincipalUpdate
            | V015Permission::PrincipalDelete
            | V015Permission::Undelete
            | V015Permission::DkimSignatureCreate
            | V015Permission::DkimSignatureGet
            | V015Permission::ApiKeyList
            | V015Permission::ApiKeyGet
            | V015Permission::ApiKeyCreate
            | V015Permission::ApiKeyUpdate
            | V015Permission::ApiKeyDelete
            | V015Permission::SpamFilterTrain
            | V015Permission::SpamFilterTest
    )
}

const fn is_user(permission: V015Permission) -> bool {
    matches!(
        permission,
        V015Permission::Authenticate
            | V015Permission::AuthenticateOauth
            | V015Permission::EmailSend
            | V015Permission::EmailReceive
            | V015Permission::ManageEncryption
            | V015Permission::ManagePasswords
            | V015Permission::JmapEmailGet
            | V015Permission::JmapMailboxGet
            | V015Permission::JmapThreadGet
            | V015Permission::JmapIdentityGet
            | V015Permission::JmapEmailSubmissionGet
            | V015Permission::JmapPushSubscriptionGet
            | V015Permission::JmapSieveScriptGet
            | V015Permission::JmapVacationResponseGet
            | V015Permission::JmapQuotaGet
            | V015Permission::JmapBlobGet
            | V015Permission::JmapEmailSet
            | V015Permission::JmapMailboxSet
            | V015Permission::JmapIdentitySet
            | V015Permission::JmapEmailSubmissionSet
            | V015Permission::JmapPushSubscriptionSet
            | V015Permission::JmapSieveScriptSet
            | V015Permission::JmapVacationResponseSet
            | V015Permission::JmapEmailChanges
            | V015Permission::JmapMailboxChanges
            | V015Permission::JmapThreadChanges
            | V015Permission::JmapIdentityChanges
            | V015Permission::JmapEmailSubmissionChanges
            | V015Permission::JmapQuotaChanges
            | V015Permission::JmapEmailCopy
            | V015Permission::JmapBlobCopy
            | V015Permission::JmapEmailImport
            | V015Permission::JmapEmailParse
            | V015Permission::JmapEmailQueryChanges
            | V015Permission::JmapMailboxQueryChanges
            | V015Permission::JmapEmailSubmissionQueryChanges
            | V015Permission::JmapSieveScriptQueryChanges
            | V015Permission::JmapQuotaQueryChanges
            | V015Permission::JmapEmailQuery
            | V015Permission::JmapMailboxQuery
            | V015Permission::JmapEmailSubmissionQuery
            | V015Permission::JmapSieveScriptQuery
            | V015Permission::JmapQuotaQuery
            | V015Permission::JmapSearchSnippet
            | V015Permission::JmapSieveScriptValidate
            | V015Permission::JmapBlobLookup
            | V015Permission::JmapBlobUpload
            | V015Permission::JmapEcho
            | V015Permission::ImapAuthenticate
            | V015Permission::ImapAclGet
            | V015Permission::ImapAclSet
            | V015Permission::ImapMyRights
            | V015Permission::ImapListRights
            | V015Permission::ImapAppend
            | V015Permission::ImapCapability
            | V015Permission::ImapId
            | V015Permission::ImapCopy
            | V015Permission::ImapMove
            | V015Permission::ImapCreate
            | V015Permission::ImapDelete
            | V015Permission::ImapEnable
            | V015Permission::ImapExpunge
            | V015Permission::ImapFetch
            | V015Permission::ImapIdle
            | V015Permission::ImapList
            | V015Permission::ImapLsub
            | V015Permission::ImapNamespace
            | V015Permission::ImapRename
            | V015Permission::ImapSearch
            | V015Permission::ImapSort
            | V015Permission::ImapSelect
            | V015Permission::ImapExamine
            | V015Permission::ImapStatus
            | V015Permission::ImapStore
            | V015Permission::ImapSubscribe
            | V015Permission::ImapThread
            | V015Permission::Pop3Authenticate
            | V015Permission::Pop3List
            | V015Permission::Pop3Uidl
            | V015Permission::Pop3Stat
            | V015Permission::Pop3Retr
            | V015Permission::Pop3Dele
            | V015Permission::SieveAuthenticate
            | V015Permission::SieveListScripts
            | V015Permission::SieveSetActive
            | V015Permission::SieveGetScript
            | V015Permission::SievePutScript
            | V015Permission::SieveDeleteScript
            | V015Permission::SieveRenameScript
            | V015Permission::SieveCheckScript
            | V015Permission::SieveHaveSpace
            | V015Permission::DavSyncCollection
            | V015Permission::DavExpandProperty
            | V015Permission::DavPrincipalAcl
            | V015Permission::DavPrincipalList
            | V015Permission::DavPrincipalSearch
            | V015Permission::DavPrincipalMatch
            | V015Permission::DavPrincipalSearchPropSet
            | V015Permission::DavFilePropFind
            | V015Permission::DavFilePropPatch
            | V015Permission::DavFileGet
            | V015Permission::DavFileMkCol
            | V015Permission::DavFileDelete
            | V015Permission::DavFilePut
            | V015Permission::DavFileCopy
            | V015Permission::DavFileMove
            | V015Permission::DavFileLock
            | V015Permission::DavFileAcl
            | V015Permission::DavCardPropFind
            | V015Permission::DavCardPropPatch
            | V015Permission::DavCardGet
            | V015Permission::DavCardMkCol
            | V015Permission::DavCardDelete
            | V015Permission::DavCardPut
            | V015Permission::DavCardCopy
            | V015Permission::DavCardMove
            | V015Permission::DavCardLock
            | V015Permission::DavCardAcl
            | V015Permission::DavCardQuery
            | V015Permission::DavCardMultiGet
            | V015Permission::DavCalPropFind
            | V015Permission::DavCalPropPatch
            | V015Permission::DavCalGet
            | V015Permission::DavCalMkCol
            | V015Permission::DavCalDelete
            | V015Permission::DavCalPut
            | V015Permission::DavCalCopy
            | V015Permission::DavCalMove
            | V015Permission::DavCalLock
            | V015Permission::DavCalAcl
            | V015Permission::DavCalQuery
            | V015Permission::DavCalMultiGet
            | V015Permission::DavCalFreeBusyQuery
            | V015Permission::CalendarAlarms
            | V015Permission::CalendarSchedulingSend
            | V015Permission::CalendarSchedulingReceive
            | V015Permission::JmapAddressBookGet
            | V015Permission::JmapAddressBookSet
            | V015Permission::JmapAddressBookChanges
            | V015Permission::JmapContactCardGet
            | V015Permission::JmapContactCardChanges
            | V015Permission::JmapContactCardQuery
            | V015Permission::JmapContactCardQueryChanges
            | V015Permission::JmapContactCardSet
            | V015Permission::JmapContactCardCopy
            | V015Permission::JmapContactCardParse
            | V015Permission::JmapFileNodeGet
            | V015Permission::JmapFileNodeSet
            | V015Permission::JmapFileNodeChanges
            | V015Permission::JmapFileNodeQuery
            | V015Permission::JmapFileNodeQueryChanges
            | V015Permission::JmapPrincipalGetAvailability
            | V015Permission::JmapPrincipalChanges
            | V015Permission::JmapPrincipalQuery
            | V015Permission::JmapPrincipalGet
            | V015Permission::JmapPrincipalQueryChanges
            | V015Permission::JmapShareNotificationGet
            | V015Permission::JmapShareNotificationSet
            | V015Permission::JmapShareNotificationChanges
            | V015Permission::JmapShareNotificationQuery
            | V015Permission::JmapShareNotificationQueryChanges
            | V015Permission::JmapCalendarGet
            | V015Permission::JmapCalendarSet
            | V015Permission::JmapCalendarChanges
            | V015Permission::JmapCalendarEventGet
            | V015Permission::JmapCalendarEventSet
            | V015Permission::JmapCalendarEventChanges
            | V015Permission::JmapCalendarEventQuery
            | V015Permission::JmapCalendarEventQueryChanges
            | V015Permission::JmapCalendarEventCopy
            | V015Permission::JmapCalendarEventParse
            | V015Permission::JmapCalendarEventNotificationGet
            | V015Permission::JmapCalendarEventNotificationSet
            | V015Permission::JmapCalendarEventNotificationChanges
            | V015Permission::JmapCalendarEventNotificationQuery
            | V015Permission::JmapCalendarEventNotificationQueryChanges
            | V015Permission::JmapParticipantIdentityGet
            | V015Permission::JmapParticipantIdentitySet
            | V015Permission::JmapParticipantIdentityChanges
    )
}
