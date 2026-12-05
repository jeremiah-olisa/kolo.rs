# Account paths and dimensions

Status: implemented in `0008_account_path.sql` (ACW3.7).

## What `Path` is

`finance."Accounts"."Path"` is a materialised hierarchy path derived from the
account's parent chain:

| Account | Parent | `Path` |
|---|---|---|
| `1000` | none | `/1000/` |
| `1100` | `1000` | `/1000/1100/` |
| `1110` | `1100` | `/1000/1100/1110/` |

The format is `parent.Path || Code || '/'`, including the account's own code.
It is **server-derived**: no request body accepts a path, and `NewAccount` has
no path field. The store computes it on create and recomputes the account plus
its whole descendant subtree on reparent or code change, in the same
transaction.

A reparent that would make an account its own ancestor (itself, or any
descendant) is rejected with `validation_failed` before any write. Legacy rows
with `NULL` paths are backfilled from the nearest known ancestor inside the same
transaction; the `0008` migration backfills existing rows with a depth guard of
32 levels.

## Why a path and not a second dimensions column

The dimension store is the existing `Accounts.MetadataJson` jsonb column with
its GIN index (`IX_Accounts_MetadataJson_gin`). Segments, tiers, departments and
other free-form dimensions belong there and are queried with containment
(`MetadataJson::jsonb @> '{"segment":"retail"}'`). Adding a second free-form
dimensions column would duplicate metadata, grow the write surface, and have no
C# counterpart or consumer.

`Path` exists only to make hierarchy queries cheap:

```sql
SELECT * FROM finance."Accounts" WHERE "Path" LIKE '/1000/%';
```

`IX_Accounts_Path` is a `text_pattern_ops` B-tree so the prefix `LIKE` is an
index range scan instead of a sequential scan.

## Wire surface

- `AccountRow.path` and `CreateAccountResponse.path` are additive, nullable
  fields.
- C# `AccountDto.Path` is nullable and reads the snake_case `path` field.
- `accounts.update_account` gained optional `code` and `parentAccountId`; a
  change to either triggers the subtree recompute. A caller-supplied `path` is
  ignored on both create and update.

## Hash freeze

`Path` is **not** part of the v3 journal hash preimage. Adding it does not
change `kolo_core::hash`; the 10,240-case corpus and the 200 golden entries
remain at 100.000%.
