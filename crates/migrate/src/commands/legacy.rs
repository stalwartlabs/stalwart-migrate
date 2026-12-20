/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use std::{path::PathBuf, sync::Arc};

use mapping::{Answers, DEFAULT_DOMAIN_FIELD, DefaultDomain, Origin, PromptId};
use source_v015::{ExportError, V015Config, V015Source};
use source_v016::{SourceConfig, V016Source};

use super::CommandError;
use crate::{cli::LegacyArgs, orchestrator::SourceVersion};

const NOT_V015: &str = "--v015-blob-store and --v015-export apply only to a v0.15 source, and the --source is not a v0.15 store";
const DROPPED_HISTORY: &str = "the received DMARC, TLS and ARF reports, the outbound report aggregation and the telemetry history of v0.15 were not migrated";
const DROPPED_CONFIGURATION: &str = "the v0.15 configuration was not migrated, including its TLS certificates; configure v1 before it serves users";
const NO_DKIM_KEYS: &str = "no DKIM keys were supplied: v1 does not sign outgoing messages until keys are added or automatic DKIM management is turned on for each domain, and the new keys are published in DNS; pass --v015-export with the output of migrate_v016.py convert to keep the v0.15 keys";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LegacySource {
    pub blob_store: Option<PathBuf>,
    pub export: Option<PathBuf>,
    pub default_domain: Option<Box<str>>,
}

pub(super) enum OpenedSource {
    V015(Arc<V015Source>),
    V016(Arc<V016Source>),
}

impl LegacySource {
    pub fn new(args: &LegacyArgs, answers: &Answers) -> Self {
        LegacySource {
            blob_store: args.v015_blob_store.clone(),
            export: args.v015_export.clone(),
            default_domain: default_domain(answers).map(Box::from),
        }
    }

    pub(super) const fn is_given(&self) -> bool {
        self.blob_store.is_some() || self.export.is_some()
    }

    pub(super) fn config(&self, source: SourceConfig) -> Result<V015Config, ExportError> {
        V015Config::from_files(
            source,
            self.blob_store.as_deref(),
            self.export.as_deref(),
            self.default_domain.clone(),
        )
    }

    pub(super) fn refuse_for_v016(&self) -> Result<(), CommandError> {
        if self.is_given() {
            Err(CommandError::Usage(NOT_V015.into()))
        } else {
            Ok(())
        }
    }
}

pub(crate) fn default_domain(answers: &Answers) -> Option<&str> {
    answers
        .get(PromptId::DefaultDomain, None)
        .and_then(|answer| answer.str(DEFAULT_DOMAIN_FIELD))
        .filter(|domain| V015Source::is_domain(domain))
}

impl OpenedSource {
    pub(super) const fn version(&self) -> SourceVersion {
        match self {
            OpenedSource::V015(_) => SourceVersion::V015,
            OpenedSource::V016(_) => SourceVersion::V016,
        }
    }

    pub(super) fn reader(&self) -> &V016Source {
        match self {
            OpenedSource::V015(source) => source.reader(),
            OpenedSource::V016(source) => source,
        }
    }

    pub(super) fn origin(&self) -> Origin {
        match self {
            OpenedSource::V015(source) => Origin::V015 {
                default_domain: source.default_domain().map(|domain| DefaultDomain {
                    names: domain.names.clone(),
                    suggested: domain.suggested.clone(),
                }),
            },
            OpenedSource::V016(_) => Origin::V016,
        }
    }

    pub(super) fn notices(&self) -> Vec<Box<str>> {
        match self {
            OpenedSource::V015(source) => {
                let mut notices = vec![DROPPED_HISTORY.into(), DROPPED_CONFIGURATION.into()];
                if source.export().dkim_keys() == 0 {
                    notices.push(NO_DKIM_KEYS.into());
                }
                notices
            }
            OpenedSource::V016(_) => Vec::new(),
        }
    }
}
