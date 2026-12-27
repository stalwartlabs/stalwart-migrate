# Change Log

All notable changes to this project will be documented in this file. This project adheres to [Semantic Versioning](https://semver.org/).

## [1.2.1] - Unreleased

### Fixed
- `prepare` reports secrets read from a file or an environment variable on objects of a tenant, and on global DNS servers and ACME providers that a tenant uses. v1 refuses them, which failed only during `run`.

## [1.2.0] - 2026-12-21

### Added
- Migration from v0.15.0 to v0.15.5 directly to v1, with incremental runs, shared blob stores and verification as for v0.16. Everything except the configuration is migrated; DKIM keys are taken from a `migrate_v016.py` export (`--v015-export`, `--v015-blob-store`). Rollback to v0.15 is not supported, and `rollback` refuses a v1 store that was migrated from it. See [Migrating from v0.15](README.md#migrating-from-v015).

### Changed
- The tool writes stores for Stalwart v1.3.1, which it now requires. A migration started with an earlier version of the tool must be finished with that version, followed by a Stalwart upgrade, or started again with a new target.
- Rollback reads stores used by Stalwart v1.3 and refuses one last used by an earlier v1 version, whose logos and templates it would lose.
- Server, tenant and domain logos move to the branding settings of v1.3, and email alerts become the email channel of the alert; rollback moves them back and reports the other alert channels and branding settings as dropped.
- Custom calendar alarm, invitation and RSVP templates and the custom RSVP URL, which v1.3 no longer has, are dropped with a warning.
- Default roles get the permissions new in v1.3 (booking pages, polls, video providers, branding, messaging gateways).
- The changed default of the maximum number of event attendees (20 to 100) adopts the v1.3 value.
- `prepare` asks whether domains disabled in v0.16, which ignored the setting, are migrated as enabled or stay disabled, since v1.3 refuses mail and sign-ins for disabled domains. Each one is reported with a warning.
- Documents sharing a mailbox name, file name, DAV resource name or UID, which v1.3 no longer allows creating, are all copied.
- Applications whose URL prefix v1.3 reserves (`book`, `poll`, `video` and `rsvp`) are reported with a warning.
- `run` refuses to reuse the blob store when `--target-path-map` moves it to another directory, and to copy the blobs into a directory inside the source blob store or the reverse.
- `prepare` asks whether to copy or reuse a blob store only where a copy is possible: a file system store that `--target-path-map`, which `prepare` now accepts as well, moves to another directory. The recommended answer is then to copy. Other blob stores are shared without a question, and plans that already have an answer work as before.
- The user name and password of a store definition can change between runs. State directories written by 1.1.0 or earlier are accepted with the login they were written with, and can change it after one run.
- The tool needs less memory for servers with many accounts or spam samples.

### Fixed
- With the open source edition as the target, administrators of a tenant no longer become administrators of the whole server: they become regular users, and the accounts, groups and resources of a tenant are denied the permissions their tenant did not allow. Each one is reported with a warning.
- Accounts, groups and roles of a tenant keep roles that belong to another tenant or to none: each tenant gets its own copy of such a role, without system-level permissions. Earlier versions removed these references, with a warning.
- In a shared blob store, a Sieve script that v0.16 already stored under the same key is no longer rewritten before the final run, and the final run restores script blobs that the blob cleanup of v0.16 deleted, also for accounts without changes. Earlier versions could not finish the final run in that case.
- A file system blob store reached through two different paths is recognised as the same store, so the copy answer no longer writes into the store of the running server.
- A blob that cannot be decoded is reported for the objects that need it, and the rest of the account is copied, instead of failing the whole account.
- File and folder names that v0.16 stored in URL encoding (`My%20File.txt` for a file that WebDAV clients created as `My File.txt`) are decoded, since v1 takes the stored name literally: clients saw the encoded names and their URLs stopped working. A name keeps its encoding, with a warning, when the folder already holds the decoded one. Servers migrated with 1.1.0 or earlier keep the encoded names; see [File names with percent signs](README.md#file-names-with-percent-signs) for how to recognise and rename them.
- Blobs that v0.15 wrote without a compression marker, and that are still in a v0.16 deployment upgraded from v0.15, no longer lose their last byte or become unreadable in v1. They are copied whole, and in a shared blob store the final run writes the affected ones again with a marker.
- Empty files that v0.15 stored in FoundationDB with compression off, which it cannot read back, are copied as empty files instead of being reported as missing and blocking `run --final`.
- Empty blobs in Azure Blob Storage, which v0.15 wrote for empty files with compression off, are read as empty instead of stopping the migration with HTTP status 416.
- The answer to copy the blobs no longer rewrites them in place when v1 uses the same blob store as v0.16 (S3, Azure, or a file system store that `--target-path-map` does not move): the store is shared, with a warning.
- Rollback with `--forward-state` warns about every account that turned on encryption of appended messages in v1 when the server-wide switch was off in v0.16, because the switch stays off.
- Rollback with `--forward-state` keeps the encryption at rest switch and the DKIM signing domain changed in v1, which v1 stores in another settings object, instead of restoring their original v0.16 values.
- A process killed while it creates the state database no longer leaves a state directory that later runs refuse.
- An account whose vacation response moves to the managed Sieve script no longer fails every later run after an interruption during the copy of its scripts, or when its scripts need more than one read.
- A settings object that v0.16 no longer fills returns to the v1 defaults at the next run, instead of keeping the value an earlier run copied.

## [1.1.0] - 2026-12-03

### Changed
- The tool writes stores for Stalwart v1.2.3, which it now requires.
- v1 FoundationDB stores are read and written with the native client of Stalwart v1.2, so the FoundationDB client library is only needed for the v0.16 store. The FoundationDB settings of a v1 target configuration use `cluster` (`{"@type": "File", "path": ...}`) instead of `clusterFile`.
- Vacation responses become the managed Sieve script of v1.2, and the active script follows them; rollback turns them back into the v0.16 `vacation` script.
- Netcup DNS servers need a CloudDNS API key, which `prepare` asks for, since v1.2 uses netcup's key-only API.
- Relay routes with a user name and secret get `Basic` authentication; FoundationDB stores get a `File` cluster with the v0.16 cluster file.
- Default roles get the permissions new in v1.2 (mail rules, blocked and safe senders, passkeys, calendar settings), and tenant administrator roles lose `fetchAnyBlob`, as in v1.2.
- The final run adds the spam filter tags new in v1.2 (`HTML_IMAGE_ONLY` and the QR code tags) with their stock scores.
- The archiving period of deleted items maps to `archiveDeletedEmailsFor`, and the changed defaults of address book and calendar names and of the user Sieve limits adopt the v1.2 values.
- Calendar colors and orders set over CalDAV (the Apple `calendar-color` and `calendar-order` properties) become the calendar color and sort order of the owner, which v1.2 serves to CalDAV and JMAP clients alike; a JMAP color or sort order already set is kept and the difference is reported. Rollback writes the calendar color and sort order back as these CalDAV properties, so CalDAV clients of v0.16 keep showing them.

### Fixed
- Rollback keeps a DMARC report record with an empty envelope sender instead of dropping the value as invalid.
- `run`, `verify` and `rollback` no longer hang on a FoundationDB v1 store configured with `cluster`: the checks that the store is not the v0.16 store, and that rollback reads a v1 store, now read that setting instead of falling back to the default cluster file.

## [1.0.9] - 2026-11-29

### Fixed
- Expired spam training samples whose blob v0.16 had already purged are dropped with a warning instead of being reported as errors, so they no longer block `run --final`.

## [1.0.8] - 2026-11-11

### Fixed
- Every run now retries the objects that failed in earlier runs, so an email whose missing blob was restored is copied by the next run without changing it in v0.16; a run that reports errors prints the `stalwart-migrate report` command that lists them.

## [1.0.7] - 2026-11-08

### Fixed
- MySQL/MariaDB stores no longer switch to the local Unix socket reported by the server, so a target on another address of the same host is no longer read through the source server's socket (and wrongly reported as a v0.16 store).
- `--owner` now also applies to file system blob stores: the files and directories the tool creates there (the spam filter models, Sieve scripts, and every blob in copy mode or rollback) get the given owner, so v1 can replace them. Files already in a shared store keep their owner.

## [1.0.6] - 2026-11-04

### Changed
- The tool writes stores for Stalwart v1.0.3, which it now requires.
- Encryption at rest stays on for the accounts that had it in v0.16: the cipher choice becomes `Enabled` with the account's public key, AES-256-GCM and ChaCha20-Poly1305 accounts get authenticated encryption on their S/MIME key, `Email.encryptAtRest` moves to `Encryption.atRestEnable`, and `Email.encryptOnAppend` is folded into each account's setting. `prepare` asks whether newly encrypted messages carry protected headers. Rollback restores the v0.16 cipher and switches.
- Public keys that v1 cannot encrypt with are reported with a warning.
- `prepare` asks which scopes migrated OAuth clients may request (mail, contacts, calendars and files by default, full access, or sign-in only). v0.16 clients had no scopes, so in v1 they were limited to sign-in.
- The v0.16 email compression setting is also applied to file blobs, which v1.0.3 configures separately.
- Rollback decrypts and decompresses the blobs v1.0.3 encrypted or compressed with zstd, using the v1 symmetric keys, and writes them back in the v0.16 format.

### Fixed
- Default roles migrated from a store first set up by an older v0.16 release lacked permissions that v1 seeds, such as `scimAccess` on System Administrator. The roles listed as default roles now get every permission the v1 default role of their kind holds and that a v0.16.0 role lacks, whatever the new permissions answer.
- Users could not list or revoke the OAuth applications they authorized unless a role already granted app password permissions and the new permissions were granted. Every role and permission list that allows sign-in now gets them.
- Custom roles with `sysEmailGet` or `sysEmailUpdate` get the matching encryption settings permission when the new permissions are granted, and `sysOAuthClient*` no longer grants the OAuth consent permissions to tenant administrators.
- `prepare` now reports an error when an account, DKIM key or other tenant-scoped object references a domain in another tenant, instead of passing and having v1 reject the object during `run`.

## [1.0.5] - 2026-11-01

### Added
- `verify` prints progress lines, also during the verification after `run --final`, and accepts `--progress-interval`.

### Changed
- The tool raises its soft open file limit to the hard limit when it starts, so large RocksDB migrations no longer stop with `Too many open files` under a low soft limit.

### Fixed
- Verify no longer reports `VanishedEmail` changelog rows holding duplicate entries as mismatched, which blocked finalising the migration.
- A stalled blob store request no longer stops verify: each blob is retried on its own, and a blob that keeps failing is reported as `could not be verified` while verify carries on.

## [1.0.4] - 2026-10-29

### Fixed
- Verify no longer reports emails whose 0.16 keywords include a `\`-prefixed system flag such as `\seen` as mismatched, which blocked finalising the migration.
- Verify no longer reports contact cards whose vCard 3.0 `N` or `ADR` has extra trailing components as mismatched.
- Removed the OpenTelemetry exporters; the release failed to build because their dependency repository was deleted.
- Registered accounts without a ChangeId counter (data predating the counter, or never used) were not listed, so run, run --final and verify skipped them silently; rollback had the same gap.
- With a shared blob store, run --final and rollback now delete the application bundle cached by the other version, so v1 no longer finds v0.16's WebUI and v0.16 no longer serves v1's after a rollback.

## [1.0.3] - 2026-10-28

### Changed
- See the [full comparison](https://github.com/stalwartlabs/stalwart-migrate/compare/v1.0.2...v1.0.3).

## [1.0.2] - 2026-10-27

### Changed
- See the [full comparison](https://github.com/stalwartlabs/stalwart-migrate/compare/v1.0.1...v1.0.2).

## [1.0.1] - 2026-10-27

### Changed
- See the [full comparison](https://github.com/stalwartlabs/stalwart-migrate/compare/v1.0.0...v1.0.1).

## [1.0.0] - 2026-10-26

### Added
- Initial release.
