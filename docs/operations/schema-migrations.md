# Server schema migration and rollback contract

OctaCity uses ordered, forward-only PostgreSQL migrations. A server accepts a
database only when the rows in `_sqlx_migrations` are an exact, uninterrupted
checksum-matching prefix of the migrations embedded in that binary:

- an empty or exact older prefix is `Pending` and may be migrated forward;
- the complete embedded history is `Current`;
- a failed row, gap, checksum change, reordered version, or migration unknown
  to the binary is `Incompatible`.

Version 0137 has two recognized checksums. A database that already built the
original runner failure index retains its original receipt. For databases that
have yet to reach 0137, the corrected migration defers index creation to 0168.
This permits an upgrade when jobs already have output containing escaped NUL.
Migration 0168 builds or replaces the diagnostic index in one transaction.
It can briefly block writes to `job_events`. The index and Run summary read
the same projection. Stored event JSON, event digests, and replay are preserved.

Readiness performs this classification without taking the migration advisory
lock. It runs the migrator only for `Pending`; `Incompatible` keeps readiness
false, so the server accepts neither management mutations nor Agent leases.
Migration failure also keeps readiness false. The failed PostgreSQL session is
discarded so its session-level advisory lock cannot block a later retry.

## Rollback from a pre-upgrade snapshot

The migration rehearsal pins `PREVIOUS_BINARY_SCHEMA_VERSION` to historical
schema version 46. The unit test checks that this baseline stays pinned and
that the current schema is newer. For an operational rollback, use the snapshot
captured before the upgrade and verify its migration history against the
specific server binary you intend to restore.

The window is snapshot-based. It does **not** permit a previous binary to open
a database already migrated by a newer binary. Before an upgrade:

1. stop mutating traffic and record the verified previous release;
2. capture the database at the schema used by that release, as part of the
   same consistency unit as object storage;
3. retain that immutable snapshot until the rollback window closes;
4. start the new binary and allow its forward migration;
5. if rollback is required, stop the new binary, restore the pre-upgrade
   consistency unit, verify the restored migration history, and only then
   start the previous binary.

Never attempt rollback by deleting `_sqlx_migrations` rows, editing checksums,
or applying ad-hoc down SQL. Those actions can make the history appear older
without restoring the data shape and object-store state expected by the old
binary.

Migration 0151 builds the Factory outbox's current-state table from the existing
journal. It holds a write lock on the journal until the backfill commits.
After the upgrade, the store updates the current state in the same SQL
statement that appends the journal record. The existing journal remains
available for reading and retains its records and identifiers.
Retention removes the current state and its journal record together in the
bounded cleanup pass. Migration 0152 also keeps publication checkpoint
cleanup under that pass by removing its cascading foreign key.
Migration 0153 adds a Run-scoped index to the current-state table. Run
snapshots count operations there and use the journal keys to read the latest
record and the original pending record when present. Diagnostics read the
latest record through the same current-state pointer.

## Executable rehearsal

The PostgreSQL migration contract creates an actual disposable database at the
pinned historical boundary, writes a durable marker, and snapshots it with
PostgreSQL `CREATE DATABASE ... TEMPLATE`. Independent restores then prove:

- the current migrator advances the snapshot and preserves its data;
- an intentionally failing transactional migration leaves neither its schema
  changes nor history row and can be retried successfully;
- the previous migration set accepts the restored snapshot and cannot observe
  the newer column;
- newer, checksum-changed, and discontinuous histories are incompatible.

CI runs this ignored integration contract with the other PostgreSQL tests. To
run it locally against a disposable PostgreSQL administration database:

```shell
export OCTACITY_POSTGRES_URL=postgres://octacity:octacity-secret@127.0.0.1:15432/postgres
cargo test -p octacity-server-store-postgres --test migrations -- --ignored
```

The configured role must be allowed to create and drop disposable databases.
The template snapshot is test evidence, not the production backup mechanism;
the coordinated database/object-store backup procedure owns that operational
mechanism. Follow [`backup-restore.md`](backup-restore.md) for
the protected recovery set, consistency boundary, and offline integrity gate.
