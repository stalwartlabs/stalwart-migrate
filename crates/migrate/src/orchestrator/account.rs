/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use crate::failpoint::failpoint;
use std::{cmp::Reverse, sync::Arc};

use model::{
    AccountRef, Collection, Issue, IssueKind, Severity, SharedDeletes, Source, Subject, Target,
};
use rustc_hash::{FxHashMap, FxHashSet};
use state::{AccountPhase, AccountState, AccountUpdate, FailedDocument, ReportRow, StateStore};

use super::{
    RegistryConverter, RemovalPolicy, RunDirection, RunKind,
    context::Context,
    damaged::DamagedReports,
    error::RunError,
    executor::{for_each_bounded, for_each_with_slots},
    job::{AccountJob, Previous, account_categories},
    stats::incr,
};

const REMOVAL_GUARD_MIN: usize = 10;
const REMOVAL_GUARD_PERCENT: usize = 10;

fn pending_changes(account: &AccountRef, state: Option<&AccountState>) -> u64 {
    match state.and_then(|state| state.checkpoint) {
        Some(checkpoint) => account.change_counter.saturating_sub(checkpoint),
        None => account.change_counter,
    }
}

pub(super) fn mass_removal(removed: usize, tracked: usize) -> bool {
    removed >= REMOVAL_GUARD_MIN && removed * 100 > tracked * REMOVAL_GUARD_PERCENT
}

struct AccountWork {
    account: AccountRef,
    state: Option<AccountState>,
    failed: Vec<FailedDocument>,
    mismatched: Vec<FailedDocument>,
    damaged: Vec<ReportRow>,
}

pub(super) struct AccountPlan {
    work: Vec<AccountWork>,
    removed: Vec<u32>,
    removals_held: bool,
}

impl AccountPlan {
    pub(super) fn removals_held(&self) -> bool {
        self.removals_held
    }

    pub(super) fn recheck(&mut self, mut damaged: DamagedReports) {
        for work in &mut self.work {
            if let Some(rows) = damaged.remove(&work.account.account_id) {
                work.damaged = rows;
            }
        }
    }

    pub(super) fn keep(&mut self, accounts: &FxHashSet<u32>) {
        self.removed
            .retain(|account_id| !accounts.contains(account_id));
    }
}

impl<S: Source, T: Target, St: StateStore, C: RegistryConverter> Context<S, T, St, C> {
    pub(super) async fn plan_accounts(
        &self,
        damaged: &[ReportRow],
    ) -> Result<AccountPlan, RunError> {
        let damaged: FxHashSet<u32> = damaged.iter().filter_map(|row| row.account_id).collect();
        let accounts = self.retry(|| self.source.accounts()).await?;
        let mut known: FxHashMap<u32, AccountState> = self
            .state
            .accounts()
            .await?
            .into_iter()
            .map(|account| (account.account_id, account))
            .collect();
        let tracked = known.len();
        let mut failed = self.failed_by_account().await?;
        let mut mismatched = self.mismatched_by_account().await?;

        let accounts_listed = accounts.len();
        let mut work = Vec::with_capacity(accounts.len());
        for account in accounts {
            let state = known.remove(&account.account_id);
            let failed = failed.remove(&account.account_id).unwrap_or_default();
            let mismatched = mismatched.remove(&account.account_id).unwrap_or_default();
            if !failed.is_empty()
                || !mismatched.is_empty()
                || damaged.contains(&account.account_id)
                || self.needs_work(&account, state.as_ref())
            {
                work.push(AccountWork {
                    account,
                    state,
                    failed,
                    mismatched,
                    damaged: Vec::new(),
                });
            } else {
                incr(&self.stats.accounts_unchanged);
            }
        }
        work.sort_unstable_by_key(|work| {
            Reverse(pending_changes(&work.account, work.state.as_ref()))
        });
        let removals_held = !self
            .removals_allowed(known.len(), tracked, accounts_listed)
            .await?;
        let removed = if removals_held {
            Vec::new()
        } else {
            known.into_keys().collect()
        };
        Ok(AccountPlan {
            work,
            removed,
            removals_held,
        })
    }

    pub(super) async fn account_pass(self: &Arc<Self>, plan: AccountPlan) -> Result<(), RunError> {
        let AccountPlan { work, removed, .. } = plan;
        tracing::info!(
            accounts = work.len(),
            removed = removed.len(),
            "account pass started"
        );

        let context = self.clone();
        for_each_with_slots(
            work,
            &self.write_slots,
            &self.shutdown,
            move |work, slot| {
                let context = context.clone();
                async move {
                    let result = context.account_task(work).await;
                    drop(slot);
                    result
                }
            },
        )
        .await?;

        let context = self.clone();
        for_each_bounded(
            removed,
            self.options.tuning.concurrency,
            &self.shutdown,
            move |account_id| {
                let context = context.clone();
                async move { context.removal_task(account_id).await }
            },
        )
        .await
    }

    pub(super) async fn wipe_target_account(&self, account_id: u32) -> Result<(), RunError> {
        let deletions = self
            .retry(|| self.target.shared_deletions(account_id))
            .await?;
        if !deletions.is_empty() {
            match self.options.shared_deletes {
                SharedDeletes::Forbid => {
                    let issues = deletions
                        .into_iter()
                        .map(|deletion| {
                            Issue::new(
                                Severity::Warning,
                                IssueKind::Skipped,
                                Subject::None,
                                format!(
                                    "not deleted outside the target: {deletion}; pass --allow-shared-deletes to delete it"
                                ),
                            )
                        })
                        .collect();
                    self.report(Some(account_id), issues).await?;
                }
                SharedDeletes::Allow => {
                    for deletion in deletions {
                        tracing::warn!(%deletion, "deleting data in a shared service");
                    }
                }
            }
        }
        self.retry(|| self.target.wipe_account(account_id)).await
    }

    async fn removals_allowed(
        &self,
        removed: usize,
        tracked: usize,
        listed: usize,
    ) -> Result<bool, RunError> {
        if removed == 0 || self.options.removals == RemovalPolicy::Allow {
            return Ok(true);
        }
        if listed != 0 && !mass_removal(removed, tracked) {
            return Ok(true);
        }
        let message = format!(
            "the source lists {removed} fewer accounts than the state database ({tracked} tracked); not wiping them. Check the source configuration or pass --allow-mass-removal"
        );
        tracing::error!("{message}");
        self.report(
            None,
            vec![Issue::new(
                Severity::Error,
                IssueKind::Skipped,
                Subject::None,
                message,
            )],
        )
        .await?;
        Ok(false)
    }

    fn needs_work(&self, account: &AccountRef, state: Option<&AccountState>) -> bool {
        match state {
            Some(state) => {
                self.options.kind == RunKind::Final
                    || state.phase != AccountPhase::Done
                    || state.checkpoint != Some(account.change_counter)
                    || !state
                        .synced
                        .contains_all(account_categories(self.options.categories))
            }
            None => true,
        }
    }

    async fn account_task(self: Arc<Self>, work: AccountWork) -> Result<(), RunError> {
        let account_id = work.account.account_id;
        let result = self.migrate_account(work).await;
        self.settle(account_id, result).await
    }

    async fn failed_by_account(&self) -> Result<FxHashMap<u32, Vec<FailedDocument>>, RunError> {
        let accepted = self.accepted_errors().await?;
        let limit = self.options.tuning.batch_ops.max(1);
        let page_limit = u32::try_from(limit).unwrap_or(u32::MAX);
        let mut failed: FxHashMap<u32, Vec<FailedDocument>> = FxHashMap::default();
        let mut from = None;
        loop {
            let page = self
                .state
                .failed_documents(accepted, from, page_limit)
                .await?;
            let Some(last) = page.last() else {
                break;
            };
            from = Some(*last);
            let complete = page.len() < limit;
            for document in page {
                if document.collection != Collection::FileNode
                    && self
                        .options
                        .categories
                        .contains_collection(document.collection)
                {
                    failed
                        .entry(document.account_id)
                        .or_default()
                        .push(document);
                }
            }
            if complete {
                break;
            }
        }
        Ok(failed)
    }

    async fn mismatched_by_account(&self) -> Result<FxHashMap<u32, Vec<FailedDocument>>, RunError> {
        let mut mismatched: FxHashMap<u32, Vec<FailedDocument>> = FxHashMap::default();
        if self.options.direction != RunDirection::Rollback {
            return Ok(mismatched);
        }
        for document in self.state.mismatched_documents().await? {
            if matches!(
                document.collection,
                Collection::Email | Collection::SieveScript
            ) && self
                .options
                .categories
                .contains_collection(document.collection)
            {
                mismatched
                    .entry(document.account_id)
                    .or_default()
                    .push(document);
            }
        }
        Ok(mismatched)
    }

    async fn removal_task(self: Arc<Self>, account_id: u32) -> Result<(), RunError> {
        self.check_shutdown()?;
        let result = async {
            tracing::info!(
                account_id,
                "account removed from source; wiping it in the target"
            );
            self.wipe_target_account(account_id).await?;
            failpoint!("account.remove_wipe");
            self.state
                .update_account(AccountUpdate::Remove { account_id })
                .await?;
            failpoint!("account.removed");
            incr(&self.stats.accounts_removed);
            Ok(())
        }
        .await;
        self.settle(account_id, result).await
    }

    async fn settle(&self, account_id: u32, result: Result<(), RunError>) -> Result<(), RunError> {
        match result {
            Err(err) if err.is_account_scoped() => {
                tracing::error!(account_id, error = %err, "account failed");
                let message = err.to_string().into_boxed_str();
                self.state
                    .update_account(AccountUpdate::Fail {
                        account_id,
                        error: message.clone(),
                    })
                    .await?;
                incr(&self.stats.accounts_failed);
                self.report(
                    Some(account_id),
                    vec![Issue::new(
                        Severity::Error,
                        IssueKind::Failed,
                        Subject::None,
                        message,
                    )],
                )
                .await
            }
            other => other,
        }
    }

    async fn migrate_account(self: &Arc<Self>, work: AccountWork) -> Result<(), RunError> {
        let AccountWork {
            account,
            state,
            failed,
            mismatched,
            damaged,
        } = work;
        self.check_shutdown()?;
        self.retry(|| self.source.catch_up()).await?;
        let previous = state.as_ref().and_then(|state| {
            state.checkpoint.map(|checkpoint| Previous {
                checkpoint,
                synced: state.synced,
            })
        });
        let bounds = self.retry(|| self.source.change_bounds(account)).await?;
        let mut job = AccountJob::new(self, account, bounds, previous);
        let result = match state {
            Some(AccountState {
                checkpoint: Some(checkpoint),
                phase,
                synced,
                ..
            }) => {
                let required = account_categories(self.options.categories);
                if account.change_counter < checkpoint {
                    self.report(
                        Some(account.account_id),
                        vec![Issue::new(
                            Severity::Warning,
                            IssueKind::Changed,
                            Subject::None,
                            format!(
                                "source change counter {} is below the checkpoint {checkpoint}; copying the account again",
                                account.change_counter
                            ),
                        )],
                    )
                    .await?;
                    job.wipe().await?;
                    job.full_copy(None).await
                } else if account.change_counter > checkpoint
                    || phase != AccountPhase::Done
                    || !synced.contains_all(required)
                    || !failed.is_empty()
                    || !mismatched.is_empty()
                {
                    job.delta(failed).await
                } else {
                    job.refresh_unlogged().await
                }
            }
            Some(AccountState {
                full_target: Some(full_target),
                ..
            }) => job.full_copy(Some(full_target)).await,
            _ => job.full_copy(None).await,
        };
        result?;
        job.rewrite(&mismatched).await?;
        job.retry_damaged(damaged).await
    }
}
