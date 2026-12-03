/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs LLC <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use types::type_state::DataType;

pub mod get;
pub mod query;

pub(crate) const QUOTA_SCOPE: &str = "account";
pub(crate) const QUOTA_RESOURCE_TYPE: &str = "octets";
pub(crate) const QUOTA_TYPES: [DataType; 5] = [
    DataType::Email,
    DataType::SieveScript,
    DataType::FileNode,
    DataType::CalendarEvent,
    DataType::ContactCard,
];
