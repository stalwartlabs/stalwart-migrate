/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use registry::schema::enums::Permission;

use super::V015Permission;

pub(super) struct Equivalent {
    pub(super) requires: &'static [V015Permission],
    pub(super) grants: &'static [Permission],
}

pub(super) const EQUIVALENTS: &[Equivalent] = &[
    Equivalent {
        requires: &[V015Permission::Impersonate],
        grants: &[Permission::Impersonate],
    },
    Equivalent {
        requires: &[V015Permission::UnlimitedRequests],
        grants: &[Permission::UnlimitedRequests],
    },
    Equivalent {
        requires: &[V015Permission::UnlimitedUploads],
        grants: &[Permission::UnlimitedUploads],
    },
    Equivalent {
        requires: &[V015Permission::Authenticate],
        grants: &[Permission::Authenticate],
    },
    Equivalent {
        requires: &[V015Permission::EmailSend],
        grants: &[Permission::EmailSend],
    },
    Equivalent {
        requires: &[V015Permission::EmailReceive],
        grants: &[Permission::EmailReceive],
    },
    Equivalent {
        requires: &[V015Permission::JmapEmailGet],
        grants: &[Permission::JmapEmailGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapMailboxGet],
        grants: &[Permission::JmapMailboxGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapThreadGet],
        grants: &[Permission::JmapThreadGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapIdentityGet],
        grants: &[Permission::JmapIdentityGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapEmailSubmissionGet],
        grants: &[Permission::JmapEmailSubmissionGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapPushSubscriptionGet],
        grants: &[Permission::JmapPushSubscriptionGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapSieveScriptGet],
        grants: &[Permission::JmapSieveScriptGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapVacationResponseGet],
        grants: &[Permission::JmapVacationResponseGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapPrincipalGet],
        grants: &[Permission::JmapPrincipalGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapQuotaGet],
        grants: &[Permission::JmapQuotaGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapBlobGet],
        grants: &[Permission::JmapBlobGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapEmailSet],
        grants: &[
            Permission::JmapEmailCreate,
            Permission::JmapEmailUpdate,
            Permission::JmapEmailDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapMailboxSet],
        grants: &[
            Permission::JmapMailboxCreate,
            Permission::JmapMailboxUpdate,
            Permission::JmapMailboxDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapIdentitySet],
        grants: &[
            Permission::JmapIdentityCreate,
            Permission::JmapIdentityUpdate,
            Permission::JmapIdentityDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapEmailSubmissionSet],
        grants: &[
            Permission::JmapEmailSubmissionCreate,
            Permission::JmapEmailSubmissionUpdate,
            Permission::JmapEmailSubmissionDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapPushSubscriptionSet],
        grants: &[
            Permission::JmapPushSubscriptionCreate,
            Permission::JmapPushSubscriptionUpdate,
            Permission::JmapPushSubscriptionDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapSieveScriptSet],
        grants: &[
            Permission::JmapSieveScriptCreate,
            Permission::JmapSieveScriptUpdate,
            Permission::JmapSieveScriptDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapVacationResponseSet],
        grants: &[
            Permission::JmapVacationResponseCreate,
            Permission::JmapVacationResponseUpdate,
            Permission::JmapVacationResponseDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapEmailChanges],
        grants: &[Permission::JmapEmailChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapMailboxChanges],
        grants: &[Permission::JmapMailboxChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapThreadChanges],
        grants: &[Permission::JmapThreadChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapIdentityChanges],
        grants: &[Permission::JmapIdentityChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapEmailSubmissionChanges],
        grants: &[Permission::JmapEmailSubmissionChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapQuotaChanges],
        grants: &[Permission::JmapQuotaChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapEmailCopy],
        grants: &[Permission::JmapEmailCopy],
    },
    Equivalent {
        requires: &[V015Permission::JmapBlobCopy],
        grants: &[Permission::JmapBlobCopy],
    },
    Equivalent {
        requires: &[V015Permission::JmapEmailImport],
        grants: &[Permission::JmapEmailImport],
    },
    Equivalent {
        requires: &[V015Permission::JmapEmailParse],
        grants: &[Permission::JmapEmailParse],
    },
    Equivalent {
        requires: &[V015Permission::JmapEmailQueryChanges],
        grants: &[Permission::JmapEmailQueryChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapMailboxQueryChanges],
        grants: &[Permission::JmapMailboxQueryChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapEmailSubmissionQueryChanges],
        grants: &[Permission::JmapEmailSubmissionQueryChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapPrincipalQueryChanges],
        grants: &[Permission::JmapPrincipalQueryChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapQuotaQueryChanges],
        grants: &[Permission::JmapQuotaQueryChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapEmailQuery],
        grants: &[Permission::JmapEmailQuery],
    },
    Equivalent {
        requires: &[V015Permission::JmapMailboxQuery],
        grants: &[Permission::JmapMailboxQuery],
    },
    Equivalent {
        requires: &[V015Permission::JmapEmailSubmissionQuery],
        grants: &[Permission::JmapEmailSubmissionQuery],
    },
    Equivalent {
        requires: &[V015Permission::JmapSieveScriptQuery],
        grants: &[Permission::JmapSieveScriptQuery],
    },
    Equivalent {
        requires: &[V015Permission::JmapPrincipalQuery],
        grants: &[Permission::JmapPrincipalQuery],
    },
    Equivalent {
        requires: &[V015Permission::JmapQuotaQuery],
        grants: &[Permission::JmapQuotaQuery],
    },
    Equivalent {
        requires: &[V015Permission::JmapSieveScriptValidate],
        grants: &[Permission::JmapSieveScriptValidate],
    },
    Equivalent {
        requires: &[V015Permission::JmapBlobLookup],
        grants: &[Permission::JmapBlobLookup],
    },
    Equivalent {
        requires: &[V015Permission::JmapBlobUpload],
        grants: &[Permission::JmapBlobUpload],
    },
    Equivalent {
        requires: &[V015Permission::ImapAuthenticate],
        grants: &[Permission::ImapAuthenticate],
    },
    Equivalent {
        requires: &[V015Permission::ImapAclGet],
        grants: &[Permission::ImapAclGet],
    },
    Equivalent {
        requires: &[V015Permission::ImapAclSet],
        grants: &[Permission::ImapAclSet],
    },
    Equivalent {
        requires: &[V015Permission::ImapMyRights],
        grants: &[Permission::ImapMyRights],
    },
    Equivalent {
        requires: &[V015Permission::ImapListRights],
        grants: &[Permission::ImapListRights],
    },
    Equivalent {
        requires: &[V015Permission::ImapAppend],
        grants: &[Permission::ImapAppend],
    },
    Equivalent {
        requires: &[V015Permission::ImapCapability],
        grants: &[Permission::ImapCapability],
    },
    Equivalent {
        requires: &[V015Permission::ImapId],
        grants: &[Permission::ImapId],
    },
    Equivalent {
        requires: &[V015Permission::ImapCopy],
        grants: &[Permission::ImapCopy],
    },
    Equivalent {
        requires: &[V015Permission::ImapMove],
        grants: &[Permission::ImapMove],
    },
    Equivalent {
        requires: &[V015Permission::ImapCreate],
        grants: &[Permission::ImapCreate],
    },
    Equivalent {
        requires: &[V015Permission::ImapDelete],
        grants: &[Permission::ImapDelete],
    },
    Equivalent {
        requires: &[V015Permission::ImapEnable],
        grants: &[Permission::ImapEnable],
    },
    Equivalent {
        requires: &[V015Permission::ImapExpunge],
        grants: &[Permission::ImapExpunge],
    },
    Equivalent {
        requires: &[V015Permission::ImapFetch],
        grants: &[Permission::ImapFetch],
    },
    Equivalent {
        requires: &[V015Permission::ImapIdle],
        grants: &[Permission::ImapIdle],
    },
    Equivalent {
        requires: &[V015Permission::ImapList],
        grants: &[Permission::ImapList],
    },
    Equivalent {
        requires: &[V015Permission::ImapLsub],
        grants: &[Permission::ImapLsub],
    },
    Equivalent {
        requires: &[V015Permission::ImapNamespace],
        grants: &[Permission::ImapNamespace],
    },
    Equivalent {
        requires: &[V015Permission::ImapRename],
        grants: &[Permission::ImapRename],
    },
    Equivalent {
        requires: &[V015Permission::ImapSearch],
        grants: &[Permission::ImapSearch],
    },
    Equivalent {
        requires: &[V015Permission::ImapSort],
        grants: &[Permission::ImapSort],
    },
    Equivalent {
        requires: &[V015Permission::ImapSelect],
        grants: &[Permission::ImapSelect],
    },
    Equivalent {
        requires: &[V015Permission::ImapExamine],
        grants: &[Permission::ImapExamine],
    },
    Equivalent {
        requires: &[V015Permission::ImapStatus],
        grants: &[Permission::ImapStatus],
    },
    Equivalent {
        requires: &[V015Permission::ImapStore],
        grants: &[Permission::ImapStore],
    },
    Equivalent {
        requires: &[V015Permission::ImapSubscribe],
        grants: &[Permission::ImapSubscribe],
    },
    Equivalent {
        requires: &[V015Permission::ImapThread],
        grants: &[Permission::ImapThread],
    },
    Equivalent {
        requires: &[V015Permission::Pop3Authenticate],
        grants: &[Permission::Pop3Authenticate],
    },
    Equivalent {
        requires: &[V015Permission::Pop3List],
        grants: &[Permission::Pop3List],
    },
    Equivalent {
        requires: &[V015Permission::Pop3Uidl],
        grants: &[Permission::Pop3Uidl],
    },
    Equivalent {
        requires: &[V015Permission::Pop3Stat],
        grants: &[Permission::Pop3Stat],
    },
    Equivalent {
        requires: &[V015Permission::Pop3Retr],
        grants: &[Permission::Pop3Retr],
    },
    Equivalent {
        requires: &[V015Permission::Pop3Dele],
        grants: &[Permission::Pop3Dele],
    },
    Equivalent {
        requires: &[V015Permission::SieveAuthenticate],
        grants: &[Permission::SieveAuthenticate],
    },
    Equivalent {
        requires: &[V015Permission::SieveListScripts],
        grants: &[Permission::SieveListScripts],
    },
    Equivalent {
        requires: &[V015Permission::SieveSetActive],
        grants: &[Permission::SieveSetActive],
    },
    Equivalent {
        requires: &[V015Permission::SieveGetScript],
        grants: &[Permission::SieveGetScript],
    },
    Equivalent {
        requires: &[V015Permission::SievePutScript],
        grants: &[Permission::SievePutScript],
    },
    Equivalent {
        requires: &[V015Permission::SieveDeleteScript],
        grants: &[Permission::SieveDeleteScript],
    },
    Equivalent {
        requires: &[V015Permission::SieveRenameScript],
        grants: &[Permission::SieveRenameScript],
    },
    Equivalent {
        requires: &[V015Permission::SieveCheckScript],
        grants: &[Permission::SieveCheckScript],
    },
    Equivalent {
        requires: &[V015Permission::SieveHaveSpace],
        grants: &[Permission::SieveHaveSpace],
    },
    Equivalent {
        requires: &[V015Permission::OauthClientRegistration],
        grants: &[Permission::OAuthClientRegistration],
    },
    Equivalent {
        requires: &[V015Permission::OauthClientOverride],
        grants: &[Permission::OAuthClientOverride],
    },
    Equivalent {
        requires: &[V015Permission::DavSyncCollection],
        grants: &[Permission::DavSyncCollection],
    },
    Equivalent {
        requires: &[V015Permission::DavExpandProperty],
        grants: &[Permission::DavExpandProperty],
    },
    Equivalent {
        requires: &[V015Permission::DavPrincipalAcl],
        grants: &[Permission::DavPrincipalAcl],
    },
    Equivalent {
        requires: &[V015Permission::DavPrincipalList],
        grants: &[Permission::DavPrincipalList],
    },
    Equivalent {
        requires: &[V015Permission::DavPrincipalMatch],
        grants: &[Permission::DavPrincipalMatch],
    },
    Equivalent {
        requires: &[V015Permission::DavPrincipalSearch],
        grants: &[Permission::DavPrincipalSearch],
    },
    Equivalent {
        requires: &[V015Permission::DavPrincipalSearchPropSet],
        grants: &[Permission::DavPrincipalSearchPropSet],
    },
    Equivalent {
        requires: &[V015Permission::DavFilePropFind],
        grants: &[Permission::DavFilePropFind],
    },
    Equivalent {
        requires: &[V015Permission::DavFilePropPatch],
        grants: &[Permission::DavFilePropPatch],
    },
    Equivalent {
        requires: &[V015Permission::DavFileGet],
        grants: &[Permission::DavFileGet],
    },
    Equivalent {
        requires: &[V015Permission::DavFileMkCol],
        grants: &[Permission::DavFileMkCol],
    },
    Equivalent {
        requires: &[V015Permission::DavFileDelete],
        grants: &[Permission::DavFileDelete],
    },
    Equivalent {
        requires: &[V015Permission::DavFilePut],
        grants: &[Permission::DavFilePut],
    },
    Equivalent {
        requires: &[V015Permission::DavFileCopy],
        grants: &[Permission::DavFileCopy],
    },
    Equivalent {
        requires: &[V015Permission::DavFileMove],
        grants: &[Permission::DavFileMove],
    },
    Equivalent {
        requires: &[V015Permission::DavFileLock],
        grants: &[Permission::DavFileLock],
    },
    Equivalent {
        requires: &[V015Permission::DavFileAcl],
        grants: &[Permission::DavFileAcl],
    },
    Equivalent {
        requires: &[V015Permission::DavCardPropFind],
        grants: &[Permission::DavCardPropFind],
    },
    Equivalent {
        requires: &[V015Permission::DavCardPropPatch],
        grants: &[Permission::DavCardPropPatch],
    },
    Equivalent {
        requires: &[V015Permission::DavCardGet],
        grants: &[Permission::DavCardGet],
    },
    Equivalent {
        requires: &[V015Permission::DavCardMkCol],
        grants: &[Permission::DavCardMkCol],
    },
    Equivalent {
        requires: &[V015Permission::DavCardDelete],
        grants: &[Permission::DavCardDelete],
    },
    Equivalent {
        requires: &[V015Permission::DavCardPut],
        grants: &[Permission::DavCardPut],
    },
    Equivalent {
        requires: &[V015Permission::DavCardCopy],
        grants: &[Permission::DavCardCopy],
    },
    Equivalent {
        requires: &[V015Permission::DavCardMove],
        grants: &[Permission::DavCardMove],
    },
    Equivalent {
        requires: &[V015Permission::DavCardLock],
        grants: &[Permission::DavCardLock],
    },
    Equivalent {
        requires: &[V015Permission::DavCardAcl],
        grants: &[Permission::DavCardAcl],
    },
    Equivalent {
        requires: &[V015Permission::DavCardQuery],
        grants: &[Permission::DavCardQuery],
    },
    Equivalent {
        requires: &[V015Permission::DavCardMultiGet],
        grants: &[Permission::DavCardMultiGet],
    },
    Equivalent {
        requires: &[V015Permission::DavCalPropFind],
        grants: &[Permission::DavCalPropFind],
    },
    Equivalent {
        requires: &[V015Permission::DavCalPropPatch],
        grants: &[Permission::DavCalPropPatch],
    },
    Equivalent {
        requires: &[V015Permission::DavCalGet],
        grants: &[Permission::DavCalGet],
    },
    Equivalent {
        requires: &[V015Permission::DavCalMkCol],
        grants: &[Permission::DavCalMkCol],
    },
    Equivalent {
        requires: &[V015Permission::DavCalDelete],
        grants: &[Permission::DavCalDelete],
    },
    Equivalent {
        requires: &[V015Permission::DavCalPut],
        grants: &[Permission::DavCalPut],
    },
    Equivalent {
        requires: &[V015Permission::DavCalCopy],
        grants: &[Permission::DavCalCopy],
    },
    Equivalent {
        requires: &[V015Permission::DavCalMove],
        grants: &[Permission::DavCalMove],
    },
    Equivalent {
        requires: &[V015Permission::DavCalLock],
        grants: &[Permission::DavCalLock],
    },
    Equivalent {
        requires: &[V015Permission::DavCalAcl],
        grants: &[Permission::DavCalAcl],
    },
    Equivalent {
        requires: &[V015Permission::DavCalQuery],
        grants: &[Permission::DavCalQuery],
    },
    Equivalent {
        requires: &[V015Permission::DavCalMultiGet],
        grants: &[Permission::DavCalMultiGet],
    },
    Equivalent {
        requires: &[V015Permission::DavCalFreeBusyQuery],
        grants: &[Permission::DavCalFreeBusyQuery],
    },
    Equivalent {
        requires: &[V015Permission::CalendarSchedulingSend],
        grants: &[Permission::CalendarSchedulingSend],
    },
    Equivalent {
        requires: &[V015Permission::CalendarSchedulingReceive],
        grants: &[Permission::CalendarSchedulingReceive],
    },
    Equivalent {
        requires: &[V015Permission::JmapAddressBookGet],
        grants: &[Permission::JmapAddressBookGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapAddressBookSet],
        grants: &[
            Permission::JmapAddressBookCreate,
            Permission::JmapAddressBookUpdate,
            Permission::JmapAddressBookDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapAddressBookChanges],
        grants: &[Permission::JmapAddressBookChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapContactCardGet],
        grants: &[Permission::JmapContactCardGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapContactCardChanges],
        grants: &[Permission::JmapContactCardChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapContactCardQuery],
        grants: &[Permission::JmapContactCardQuery],
    },
    Equivalent {
        requires: &[V015Permission::JmapContactCardQueryChanges],
        grants: &[Permission::JmapContactCardQueryChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapContactCardSet],
        grants: &[
            Permission::JmapContactCardCreate,
            Permission::JmapContactCardUpdate,
            Permission::JmapContactCardDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapContactCardCopy],
        grants: &[Permission::JmapContactCardCopy],
    },
    Equivalent {
        requires: &[V015Permission::JmapContactCardParse],
        grants: &[Permission::JmapContactCardParse],
    },
    Equivalent {
        requires: &[V015Permission::JmapFileNodeGet],
        grants: &[Permission::JmapFileNodeGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapFileNodeSet],
        grants: &[
            Permission::JmapFileNodeCreate,
            Permission::JmapFileNodeUpdate,
            Permission::JmapFileNodeDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapFileNodeChanges],
        grants: &[Permission::JmapFileNodeChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapFileNodeQuery],
        grants: &[Permission::JmapFileNodeQuery],
    },
    Equivalent {
        requires: &[V015Permission::JmapFileNodeQueryChanges],
        grants: &[Permission::JmapFileNodeQueryChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapPrincipalGetAvailability],
        grants: &[Permission::JmapPrincipalGetAvailability],
    },
    Equivalent {
        requires: &[V015Permission::JmapPrincipalChanges],
        grants: &[Permission::JmapPrincipalChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapShareNotificationGet],
        grants: &[Permission::JmapShareNotificationGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapShareNotificationSet],
        grants: &[
            Permission::JmapShareNotificationCreate,
            Permission::JmapShareNotificationUpdate,
            Permission::JmapShareNotificationDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapShareNotificationChanges],
        grants: &[Permission::JmapShareNotificationChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapShareNotificationQuery],
        grants: &[Permission::JmapShareNotificationQuery],
    },
    Equivalent {
        requires: &[V015Permission::JmapShareNotificationQueryChanges],
        grants: &[Permission::JmapShareNotificationQueryChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarGet],
        grants: &[Permission::JmapCalendarGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarSet],
        grants: &[
            Permission::JmapCalendarCreate,
            Permission::JmapCalendarUpdate,
            Permission::JmapCalendarDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarChanges],
        grants: &[Permission::JmapCalendarChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarEventGet],
        grants: &[Permission::JmapCalendarEventGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarEventSet],
        grants: &[
            Permission::JmapCalendarEventCreate,
            Permission::JmapCalendarEventUpdate,
            Permission::JmapCalendarEventDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarEventChanges],
        grants: &[Permission::JmapCalendarEventChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarEventQuery],
        grants: &[Permission::JmapCalendarEventQuery],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarEventQueryChanges],
        grants: &[Permission::JmapCalendarEventQueryChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarEventCopy],
        grants: &[Permission::JmapCalendarEventCopy],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarEventParse],
        grants: &[Permission::JmapCalendarEventParse],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarEventNotificationGet],
        grants: &[Permission::JmapCalendarEventNotificationGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarEventNotificationSet],
        grants: &[
            Permission::JmapCalendarEventNotificationCreate,
            Permission::JmapCalendarEventNotificationUpdate,
            Permission::JmapCalendarEventNotificationDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarEventNotificationChanges],
        grants: &[Permission::JmapCalendarEventNotificationChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarEventNotificationQuery],
        grants: &[Permission::JmapCalendarEventNotificationQuery],
    },
    Equivalent {
        requires: &[V015Permission::JmapCalendarEventNotificationQueryChanges],
        grants: &[Permission::JmapCalendarEventNotificationQueryChanges],
    },
    Equivalent {
        requires: &[V015Permission::JmapParticipantIdentityGet],
        grants: &[Permission::JmapParticipantIdentityGet],
    },
    Equivalent {
        requires: &[V015Permission::JmapParticipantIdentitySet],
        grants: &[
            Permission::JmapParticipantIdentityCreate,
            Permission::JmapParticipantIdentityUpdate,
            Permission::JmapParticipantIdentityDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::JmapParticipantIdentityChanges],
        grants: &[Permission::JmapParticipantIdentityChanges],
    },
    Equivalent {
        requires: &[
            V015Permission::JmapFileNodeGet,
            V015Permission::JmapFileNodeSet,
        ],
        grants: &[Permission::JmapFileNodeCopy],
    },
    Equivalent {
        requires: &[V015Permission::JmapEcho],
        grants: &[Permission::JmapCoreEcho],
    },
    Equivalent {
        requires: &[V015Permission::JmapSearchSnippet],
        grants: &[Permission::JmapSearchSnippetGet],
    },
    Equivalent {
        requires: &[V015Permission::AiModelInteract],
        grants: &[Permission::InteractAi],
    },
    Equivalent {
        requires: &[V015Permission::CalendarAlarms],
        grants: &[Permission::CalendarAlarmsSend],
    },
    Equivalent {
        requires: &[V015Permission::ManagePasswords],
        grants: &[
            Permission::SysAccountPasswordGet,
            Permission::SysAccountPasswordUpdate,
            Permission::SysAppPasswordGet,
            Permission::SysAppPasswordCreate,
            Permission::SysAppPasswordUpdate,
            Permission::SysAppPasswordDestroy,
            Permission::SysAppPasswordQuery,
        ],
    },
    Equivalent {
        requires: &[V015Permission::ManageEncryption],
        grants: &[
            Permission::SysPublicKeyGet,
            Permission::SysPublicKeyCreate,
            Permission::SysPublicKeyUpdate,
            Permission::SysPublicKeyDestroy,
            Permission::SysPublicKeyQuery,
            Permission::SysAccountSettingsGet,
        ],
    },
    Equivalent {
        requires: &[V015Permission::IndividualGet, V015Permission::GroupGet],
        grants: &[Permission::SysAccountGet],
    },
    Equivalent {
        requires: &[V015Permission::IndividualList, V015Permission::GroupList],
        grants: &[Permission::SysAccountQuery],
    },
    Equivalent {
        requires: &[
            V015Permission::IndividualCreate,
            V015Permission::GroupCreate,
        ],
        grants: &[Permission::SysAccountCreate],
    },
    Equivalent {
        requires: &[
            V015Permission::IndividualUpdate,
            V015Permission::GroupUpdate,
        ],
        grants: &[Permission::SysAccountUpdate],
    },
    Equivalent {
        requires: &[
            V015Permission::IndividualDelete,
            V015Permission::GroupDelete,
        ],
        grants: &[Permission::SysAccountDestroy],
    },
    Equivalent {
        requires: &[V015Permission::DomainGet],
        grants: &[Permission::SysDomainGet],
    },
    Equivalent {
        requires: &[V015Permission::DomainList],
        grants: &[Permission::SysDomainQuery],
    },
    Equivalent {
        requires: &[V015Permission::DomainCreate],
        grants: &[Permission::SysDomainCreate],
    },
    Equivalent {
        requires: &[V015Permission::DomainUpdate],
        grants: &[Permission::SysDomainUpdate],
    },
    Equivalent {
        requires: &[V015Permission::DomainDelete],
        grants: &[Permission::SysDomainDestroy],
    },
    Equivalent {
        requires: &[V015Permission::TenantGet],
        grants: &[Permission::SysTenantGet],
    },
    Equivalent {
        requires: &[V015Permission::TenantList],
        grants: &[Permission::SysTenantQuery],
    },
    Equivalent {
        requires: &[V015Permission::TenantCreate],
        grants: &[Permission::SysTenantCreate],
    },
    Equivalent {
        requires: &[V015Permission::TenantUpdate],
        grants: &[Permission::SysTenantUpdate],
    },
    Equivalent {
        requires: &[V015Permission::TenantDelete],
        grants: &[Permission::SysTenantDestroy],
    },
    Equivalent {
        requires: &[V015Permission::MailingListGet],
        grants: &[Permission::SysMailingListGet],
    },
    Equivalent {
        requires: &[V015Permission::MailingListList],
        grants: &[Permission::SysMailingListQuery],
    },
    Equivalent {
        requires: &[V015Permission::MailingListCreate],
        grants: &[Permission::SysMailingListCreate],
    },
    Equivalent {
        requires: &[V015Permission::MailingListUpdate],
        grants: &[Permission::SysMailingListUpdate],
    },
    Equivalent {
        requires: &[V015Permission::MailingListDelete],
        grants: &[Permission::SysMailingListDestroy],
    },
    Equivalent {
        requires: &[V015Permission::RoleGet],
        grants: &[Permission::SysRoleGet],
    },
    Equivalent {
        requires: &[V015Permission::RoleList],
        grants: &[Permission::SysRoleQuery],
    },
    Equivalent {
        requires: &[V015Permission::RoleCreate],
        grants: &[Permission::SysRoleCreate],
    },
    Equivalent {
        requires: &[V015Permission::RoleUpdate],
        grants: &[Permission::SysRoleUpdate],
    },
    Equivalent {
        requires: &[V015Permission::RoleDelete],
        grants: &[Permission::SysRoleDestroy],
    },
    Equivalent {
        requires: &[V015Permission::OauthClientGet],
        grants: &[Permission::SysOAuthClientGet],
    },
    Equivalent {
        requires: &[V015Permission::OauthClientList],
        grants: &[Permission::SysOAuthClientQuery],
    },
    Equivalent {
        requires: &[V015Permission::OauthClientCreate],
        grants: &[Permission::SysOAuthClientCreate],
    },
    Equivalent {
        requires: &[V015Permission::OauthClientUpdate],
        grants: &[Permission::SysOAuthClientUpdate],
    },
    Equivalent {
        requires: &[V015Permission::OauthClientDelete],
        grants: &[Permission::SysOAuthClientDestroy],
    },
    Equivalent {
        requires: &[V015Permission::ApiKeyGet],
        grants: &[Permission::SysApiKeyGet],
    },
    Equivalent {
        requires: &[V015Permission::ApiKeyList],
        grants: &[Permission::SysApiKeyQuery],
    },
    Equivalent {
        requires: &[V015Permission::ApiKeyCreate],
        grants: &[Permission::SysApiKeyCreate],
    },
    Equivalent {
        requires: &[V015Permission::ApiKeyUpdate],
        grants: &[Permission::SysApiKeyUpdate],
    },
    Equivalent {
        requires: &[V015Permission::ApiKeyDelete],
        grants: &[Permission::SysApiKeyDestroy],
    },
    Equivalent {
        requires: &[V015Permission::MessageQueueGet],
        grants: &[Permission::SysQueuedMessageGet],
    },
    Equivalent {
        requires: &[V015Permission::MessageQueueList],
        grants: &[Permission::SysQueuedMessageQuery],
    },
    Equivalent {
        requires: &[V015Permission::MessageQueueUpdate],
        grants: &[Permission::SysQueuedMessageUpdate],
    },
    Equivalent {
        requires: &[V015Permission::MessageQueueDelete],
        grants: &[Permission::SysQueuedMessageDestroy],
    },
    Equivalent {
        requires: &[V015Permission::OutgoingReportGet],
        grants: &[
            Permission::SysDmarcInternalReportGet,
            Permission::SysTlsInternalReportGet,
        ],
    },
    Equivalent {
        requires: &[V015Permission::IncomingReportGet],
        grants: &[
            Permission::SysArfExternalReportGet,
            Permission::SysDmarcExternalReportGet,
            Permission::SysTlsExternalReportGet,
        ],
    },
    Equivalent {
        requires: &[V015Permission::OutgoingReportList],
        grants: &[
            Permission::SysDmarcInternalReportQuery,
            Permission::SysTlsInternalReportQuery,
        ],
    },
    Equivalent {
        requires: &[V015Permission::IncomingReportList],
        grants: &[
            Permission::SysArfExternalReportQuery,
            Permission::SysDmarcExternalReportQuery,
            Permission::SysTlsExternalReportQuery,
        ],
    },
    Equivalent {
        requires: &[V015Permission::OutgoingReportDelete],
        grants: &[
            Permission::SysDmarcInternalReportDestroy,
            Permission::SysTlsInternalReportDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::IncomingReportDelete],
        grants: &[
            Permission::SysArfExternalReportDestroy,
            Permission::SysDmarcExternalReportDestroy,
            Permission::SysTlsExternalReportDestroy,
        ],
    },
    Equivalent {
        requires: &[V015Permission::DkimSignatureGet],
        grants: &[
            Permission::SysDkimSignatureGet,
            Permission::SysDkimSignatureQuery,
        ],
    },
    Equivalent {
        requires: &[V015Permission::DkimSignatureCreate],
        grants: &[Permission::SysDkimSignatureCreate],
    },
    Equivalent {
        requires: &[V015Permission::SettingsUpdate],
        grants: &[Permission::SysDkimSignatureUpdate],
    },
    Equivalent {
        requires: &[V015Permission::SettingsDelete],
        grants: &[Permission::SysDkimSignatureDestroy],
    },
    Equivalent {
        requires: &[V015Permission::Undelete],
        grants: &[
            Permission::SysArchivedItemGet,
            Permission::SysArchivedItemQuery,
            Permission::SysArchivedItemUpdate,
        ],
    },
    Equivalent {
        requires: &[V015Permission::BlobFetch],
        grants: &[Permission::FetchAnyBlob],
    },
    Equivalent {
        requires: &[V015Permission::LogsView],
        grants: &[Permission::SysLogGet, Permission::SysLogQuery],
    },
    Equivalent {
        requires: &[V015Permission::TracingGet],
        grants: &[Permission::SysTraceGet],
    },
    Equivalent {
        requires: &[V015Permission::TracingList],
        grants: &[Permission::SysTraceQuery],
    },
    Equivalent {
        requires: &[V015Permission::TracingLive],
        grants: &[Permission::LiveTracing],
    },
    Equivalent {
        requires: &[V015Permission::MetricsList],
        grants: &[Permission::SysMetricGet, Permission::SysMetricQuery],
    },
    Equivalent {
        requires: &[V015Permission::MetricsLive],
        grants: &[Permission::LiveMetrics],
    },
    Equivalent {
        requires: &[V015Permission::SpamFilterTrain],
        grants: &[Permission::SysSpamTrainingSampleCreate],
    },
    Equivalent {
        requires: &[
            V015Permission::PurgeBlobStore,
            V015Permission::PurgeDataStore,
            V015Permission::PurgeInMemoryStore,
        ],
        grants: &[Permission::TaskStoreMaintenance],
    },
    Equivalent {
        requires: &[V015Permission::PurgeAccount, V015Permission::FtsReindex],
        grants: &[Permission::TaskAccountMaintenance],
    },
    Equivalent {
        requires: &[V015Permission::SettingsReload],
        grants: &[
            Permission::ActionReloadSettings,
            Permission::ActionReloadTlsCertificates,
            Permission::ActionReloadLookupStores,
            Permission::ActionReloadBlockedIps,
            Permission::SysActionCreate,
        ],
    },
    Equivalent {
        requires: &[V015Permission::WebadminUpdate],
        grants: &[Permission::ActionUpdateApps, Permission::SysActionCreate],
    },
    Equivalent {
        requires: &[V015Permission::Troubleshoot],
        grants: &[
            Permission::ActionTroubleshootDmarc,
            Permission::LiveDeliveryTest,
            Permission::SysActionCreate,
        ],
    },
    Equivalent {
        requires: &[V015Permission::SpamFilterTest],
        grants: &[Permission::ActionClassifySpam, Permission::SysActionCreate],
    },
    Equivalent {
        requires: &[V015Permission::SettingsList],
        grants: &[
            Permission::SysAcmeProviderGet,
            Permission::SysAcmeProviderQuery,
            Permission::SysAddressBookGet,
            Permission::SysAiModelGet,
            Permission::SysAiModelQuery,
            Permission::SysAlertGet,
            Permission::SysAlertQuery,
            Permission::SysAllowedIpGet,
            Permission::SysAllowedIpQuery,
            Permission::SysApplicationGet,
            Permission::SysApplicationQuery,
            Permission::SysAsnGet,
            Permission::SysAuthenticationGet,
            Permission::SysBlobStoreGet,
            Permission::SysBlockedIpGet,
            Permission::SysBlockedIpQuery,
            Permission::SysCacheGet,
            Permission::SysCalendarGet,
            Permission::SysCalendarAlarmGet,
            Permission::SysCalendarSchedulingGet,
            Permission::SysCertificateGet,
            Permission::SysCertificateQuery,
            Permission::SysClusterRoleGet,
            Permission::SysClusterRoleQuery,
            Permission::SysCoordinatorGet,
            Permission::SysDataRetentionGet,
            Permission::SysDataStoreGet,
            Permission::SysDirectoryGet,
            Permission::SysDirectoryQuery,
            Permission::SysDkimReportSettingsGet,
            Permission::SysDmarcReportSettingsGet,
            Permission::SysDnsResolverGet,
            Permission::SysDnsServerGet,
            Permission::SysDnsServerQuery,
            Permission::SysDsnReportSettingsGet,
            Permission::SysEmailGet,
            Permission::SysEnterpriseGet,
            Permission::SysEventTracingLevelGet,
            Permission::SysEventTracingLevelQuery,
            Permission::SysFileStorageGet,
            Permission::SysHttpGet,
            Permission::SysHttpFormGet,
            Permission::SysHttpLookupGet,
            Permission::SysHttpLookupQuery,
            Permission::SysImapGet,
            Permission::SysInMemoryStoreGet,
            Permission::SysJmapGet,
            Permission::SysMemoryLookupKeyGet,
            Permission::SysMemoryLookupKeyQuery,
            Permission::SysMemoryLookupKeyValueGet,
            Permission::SysMemoryLookupKeyValueQuery,
            Permission::SysMetricsGet,
            Permission::SysMetricsStoreGet,
            Permission::SysMtaConnectionStrategyGet,
            Permission::SysMtaConnectionStrategyQuery,
            Permission::SysMtaDeliveryScheduleGet,
            Permission::SysMtaDeliveryScheduleQuery,
            Permission::SysMtaExtensionsGet,
            Permission::SysMtaHookGet,
            Permission::SysMtaHookQuery,
            Permission::SysMtaInboundSessionGet,
            Permission::SysMtaInboundThrottleGet,
            Permission::SysMtaInboundThrottleQuery,
            Permission::SysMtaMilterGet,
            Permission::SysMtaMilterQuery,
            Permission::SysMtaOutboundStrategyGet,
            Permission::SysMtaOutboundThrottleGet,
            Permission::SysMtaOutboundThrottleQuery,
            Permission::SysMtaQueueQuotaGet,
            Permission::SysMtaQueueQuotaQuery,
            Permission::SysMtaRouteGet,
            Permission::SysMtaRouteQuery,
            Permission::SysMtaStageAuthGet,
            Permission::SysMtaStageConnectGet,
            Permission::SysMtaStageDataGet,
            Permission::SysMtaStageEhloGet,
            Permission::SysMtaStageMailGet,
            Permission::SysMtaStageRcptGet,
            Permission::SysMtaStsGet,
            Permission::SysMtaTlsStrategyGet,
            Permission::SysMtaTlsStrategyQuery,
            Permission::SysMtaVirtualQueueGet,
            Permission::SysMtaVirtualQueueQuery,
            Permission::SysNetworkListenerGet,
            Permission::SysNetworkListenerQuery,
            Permission::SysOidcProviderGet,
            Permission::SysReportSettingsGet,
            Permission::SysSearchGet,
            Permission::SysSearchStoreGet,
            Permission::SysSecurityGet,
            Permission::SysSenderAuthGet,
            Permission::SysSharingGet,
            Permission::SysSieveSystemInterpreterGet,
            Permission::SysSieveSystemScriptGet,
            Permission::SysSieveSystemScriptQuery,
            Permission::SysSieveUserInterpreterGet,
            Permission::SysSieveUserScriptGet,
            Permission::SysSieveUserScriptQuery,
            Permission::SysSpamClassifierGet,
            Permission::SysSpamDnsblServerGet,
            Permission::SysSpamDnsblServerQuery,
            Permission::SysSpamDnsblSettingsGet,
            Permission::SysSpamFileExtensionGet,
            Permission::SysSpamFileExtensionQuery,
            Permission::SysSpamLlmGet,
            Permission::SysSpamPyzorGet,
            Permission::SysSpamRuleGet,
            Permission::SysSpamRuleQuery,
            Permission::SysSpamSettingsGet,
            Permission::SysSpamTagGet,
            Permission::SysSpamTagQuery,
            Permission::SysSpfReportSettingsGet,
            Permission::SysStoreLookupGet,
            Permission::SysStoreLookupQuery,
            Permission::SysSystemSettingsGet,
            Permission::SysTaskManagerGet,
            Permission::SysTlsReportSettingsGet,
            Permission::SysTracerGet,
            Permission::SysTracerQuery,
            Permission::SysTracingStoreGet,
            Permission::SysWebDavGet,
            Permission::SysWebHookGet,
            Permission::SysWebHookQuery,
        ],
    },
    Equivalent {
        requires: &[V015Permission::SettingsUpdate],
        grants: &[
            Permission::SysAcmeProviderCreate,
            Permission::SysAcmeProviderUpdate,
            Permission::SysAddressBookUpdate,
            Permission::SysAiModelCreate,
            Permission::SysAiModelUpdate,
            Permission::SysAlertCreate,
            Permission::SysAlertUpdate,
            Permission::SysAllowedIpCreate,
            Permission::SysAllowedIpUpdate,
            Permission::SysApplicationCreate,
            Permission::SysApplicationUpdate,
            Permission::SysAsnUpdate,
            Permission::SysAuthenticationUpdate,
            Permission::SysBlobStoreUpdate,
            Permission::SysBlockedIpCreate,
            Permission::SysBlockedIpUpdate,
            Permission::SysCacheUpdate,
            Permission::SysCalendarUpdate,
            Permission::SysCalendarAlarmUpdate,
            Permission::SysCalendarSchedulingUpdate,
            Permission::SysCertificateCreate,
            Permission::SysCertificateUpdate,
            Permission::SysClusterRoleCreate,
            Permission::SysClusterRoleUpdate,
            Permission::SysCoordinatorUpdate,
            Permission::SysDataRetentionUpdate,
            Permission::SysDataStoreUpdate,
            Permission::SysDirectoryCreate,
            Permission::SysDirectoryUpdate,
            Permission::SysDkimReportSettingsUpdate,
            Permission::SysDmarcReportSettingsUpdate,
            Permission::SysDnsResolverUpdate,
            Permission::SysDnsServerCreate,
            Permission::SysDnsServerUpdate,
            Permission::SysDsnReportSettingsUpdate,
            Permission::SysEmailUpdate,
            Permission::SysEnterpriseUpdate,
            Permission::SysEventTracingLevelCreate,
            Permission::SysEventTracingLevelUpdate,
            Permission::SysFileStorageUpdate,
            Permission::SysHttpUpdate,
            Permission::SysHttpFormUpdate,
            Permission::SysHttpLookupCreate,
            Permission::SysHttpLookupUpdate,
            Permission::SysImapUpdate,
            Permission::SysInMemoryStoreUpdate,
            Permission::SysJmapUpdate,
            Permission::SysMemoryLookupKeyCreate,
            Permission::SysMemoryLookupKeyUpdate,
            Permission::SysMemoryLookupKeyValueCreate,
            Permission::SysMemoryLookupKeyValueUpdate,
            Permission::SysMetricsUpdate,
            Permission::SysMetricsStoreUpdate,
            Permission::SysMtaConnectionStrategyCreate,
            Permission::SysMtaConnectionStrategyUpdate,
            Permission::SysMtaDeliveryScheduleCreate,
            Permission::SysMtaDeliveryScheduleUpdate,
            Permission::SysMtaExtensionsUpdate,
            Permission::SysMtaHookCreate,
            Permission::SysMtaHookUpdate,
            Permission::SysMtaInboundSessionUpdate,
            Permission::SysMtaInboundThrottleCreate,
            Permission::SysMtaInboundThrottleUpdate,
            Permission::SysMtaMilterCreate,
            Permission::SysMtaMilterUpdate,
            Permission::SysMtaOutboundStrategyUpdate,
            Permission::SysMtaOutboundThrottleCreate,
            Permission::SysMtaOutboundThrottleUpdate,
            Permission::SysMtaQueueQuotaCreate,
            Permission::SysMtaQueueQuotaUpdate,
            Permission::SysMtaRouteCreate,
            Permission::SysMtaRouteUpdate,
            Permission::SysMtaStageAuthUpdate,
            Permission::SysMtaStageConnectUpdate,
            Permission::SysMtaStageDataUpdate,
            Permission::SysMtaStageEhloUpdate,
            Permission::SysMtaStageMailUpdate,
            Permission::SysMtaStageRcptUpdate,
            Permission::SysMtaStsUpdate,
            Permission::SysMtaTlsStrategyCreate,
            Permission::SysMtaTlsStrategyUpdate,
            Permission::SysMtaVirtualQueueCreate,
            Permission::SysMtaVirtualQueueUpdate,
            Permission::SysNetworkListenerCreate,
            Permission::SysNetworkListenerUpdate,
            Permission::SysOidcProviderUpdate,
            Permission::SysReportSettingsUpdate,
            Permission::SysSearchUpdate,
            Permission::SysSearchStoreUpdate,
            Permission::SysSecurityUpdate,
            Permission::SysSenderAuthUpdate,
            Permission::SysSharingUpdate,
            Permission::SysSieveSystemInterpreterUpdate,
            Permission::SysSieveSystemScriptCreate,
            Permission::SysSieveSystemScriptUpdate,
            Permission::SysSieveUserInterpreterUpdate,
            Permission::SysSieveUserScriptCreate,
            Permission::SysSieveUserScriptUpdate,
            Permission::SysSpamClassifierUpdate,
            Permission::SysSpamDnsblServerCreate,
            Permission::SysSpamDnsblServerUpdate,
            Permission::SysSpamDnsblSettingsUpdate,
            Permission::SysSpamFileExtensionCreate,
            Permission::SysSpamFileExtensionUpdate,
            Permission::SysSpamLlmUpdate,
            Permission::SysSpamPyzorUpdate,
            Permission::SysSpamRuleCreate,
            Permission::SysSpamRuleUpdate,
            Permission::SysSpamSettingsUpdate,
            Permission::SysSpamTagCreate,
            Permission::SysSpamTagUpdate,
            Permission::SysSpfReportSettingsUpdate,
            Permission::SysStoreLookupCreate,
            Permission::SysStoreLookupUpdate,
            Permission::SysSystemSettingsUpdate,
            Permission::SysTaskManagerUpdate,
            Permission::SysTlsReportSettingsUpdate,
            Permission::SysTracerCreate,
            Permission::SysTracerUpdate,
            Permission::SysTracingStoreUpdate,
            Permission::SysWebDavUpdate,
            Permission::SysWebHookCreate,
            Permission::SysWebHookUpdate,
        ],
    },
    Equivalent {
        requires: &[V015Permission::SettingsDelete],
        grants: &[
            Permission::SysAcmeProviderDestroy,
            Permission::SysAiModelDestroy,
            Permission::SysAlertDestroy,
            Permission::SysAllowedIpDestroy,
            Permission::SysApplicationDestroy,
            Permission::SysBlockedIpDestroy,
            Permission::SysCertificateDestroy,
            Permission::SysClusterRoleDestroy,
            Permission::SysDirectoryDestroy,
            Permission::SysDnsServerDestroy,
            Permission::SysEventTracingLevelDestroy,
            Permission::SysHttpLookupDestroy,
            Permission::SysMemoryLookupKeyDestroy,
            Permission::SysMemoryLookupKeyValueDestroy,
            Permission::SysMtaConnectionStrategyDestroy,
            Permission::SysMtaDeliveryScheduleDestroy,
            Permission::SysMtaHookDestroy,
            Permission::SysMtaInboundThrottleDestroy,
            Permission::SysMtaMilterDestroy,
            Permission::SysMtaOutboundThrottleDestroy,
            Permission::SysMtaQueueQuotaDestroy,
            Permission::SysMtaRouteDestroy,
            Permission::SysMtaTlsStrategyDestroy,
            Permission::SysMtaVirtualQueueDestroy,
            Permission::SysNetworkListenerDestroy,
            Permission::SysSieveSystemScriptDestroy,
            Permission::SysSieveUserScriptDestroy,
            Permission::SysSpamDnsblServerDestroy,
            Permission::SysSpamFileExtensionDestroy,
            Permission::SysSpamRuleDestroy,
            Permission::SysSpamTagDestroy,
            Permission::SysStoreLookupDestroy,
            Permission::SysTracerDestroy,
            Permission::SysWebHookDestroy,
        ],
    },
];
