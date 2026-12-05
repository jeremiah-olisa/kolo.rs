# Account posting policies

Account-level, opt-in controls on top of the existing chart-of-accounts
guards. They are additive: every account created before this feature reads
`NULL`/`NULL`/`NULL`/`Both` and behaves exactly as before.

## Fields

| Wire name (snake / camel) | DB column | Type | Default | Meaning |
|---|---|---|---|---|
| `maximum_balance` / `maximumBalance` | `MaximumBalance` | `numeric(20,8) NULL` | `NULL` (no cap) | Ceiling on the **signed natural-direction** balance. Equal is allowed. Evaluated after all lines in the entry. |
| `minimum_transaction_amount` / `minimumTransactionAmount` | `MinimumTransactionAmount` | `numeric(20,8) NULL` | `NULL` (no floor) | Per-line **absolute** amount floor. Equal is allowed. Must be `>= 0`. |
| `maximum_transaction_amount` / `maximumTransactionAmount` | `MaximumTransactionAmount` | `numeric(20,8) NULL` | `NULL` (no ceiling) | Per-line **absolute** amount ceiling. Equal is allowed. Must be `>= 0`. A ceiling of `0` freezes the account. |
| `allowed_posting_sides` / `allowedPostingSides` | `AllowedPostingSides` | `varchar(16) NOT NULL` | `'Both'` | `Both`, `DebitOnly`, or `CreditOnly`. Checked per line, before balance rules. |

`maximum_balance` may be negative (for contra-position accounts). The existing
`minimum_balance`, `allow_negative_balance`, and `allow_contra_normal_posting`
fields keep their exact semantics, including the rule that the floor is inert
unless contra-normal posting is enabled.

## Create and update

`accounts.create_account` accepts all four fields as optional properties. Omitted
values default to `NULL`/`NULL`/`NULL`/`Both`.

`accounts.update_account` treats each nullable field independently:

```json
{
  "accountId": "…",
  "maximumBalance": "500000.00",
  "minimumTransactionAmount": "2.00",
  "maximumTransactionAmount": "25000.00",
  "allowedPostingSides": "CreditOnly",
  "clearMaximumBalance": false,
  "clearMinimumTransactionAmount": false,
  "clearMaximumTransactionAmount": false
}
```

- Omitted/`null` leaves the stored value unchanged.
- `clearMaximumBalance` (and the matching flags for the other two amounts) sets
  the column back to `NULL`.
- A value and its clear flag supplied together is a `validation_failed` error.
- `allowed_posting_sides` has no clear flag because `Both` is the clear value.
- The action still returns `{ "updated": true }`; read the account back with
  `accounts.list_accounts`.

## Validation

Rejected with `validation_failed` (HTTP 400), before any write:

- a transaction amount below zero;
- `minimumTransactionAmount > maximumTransactionAmount`;
- `minimumBalance > maximumBalance`;
- any money value with more than 8 decimal places;
- metadata that is not a JSON object, exceeds 65,536 UTF-8 bytes, or has a
  top-level key that is empty or longer than 128 Unicode scalar values;
- an update that sets `maximumBalance` below the account's current natural
  balance.

## Posting enforcement

For `journal.record_entry` (a standard posting), in order:

1. request shape (line count, positivity, 8 dp, balanced, mixed currency);
2. system-account gate;
3. per line: allowed side, then minimum amount, then maximum amount;
4. per account: existing contra-normal, existing non-negative, existing
   minimum balance, then the new maximum balance;
5. line currency must equal the account currency.

Comparisons are scale-aligned; equal to any floor/ceiling is allowed. A
rejection writes zero journal entries and zero journal lines and does not
consume a sequence number.

## Exemptions

- **Closing entries** are exempt from the four new policies; the existing
  contra-normal, non-negative, and minimum-balance rules still run exactly as
  before. Closing bypasses the period lock via the trusted internal posting
  kind, not via a caller-supplied `source`.
- **True reversals** are exempt from the four new policies. The existing
  contra-normal, non-negative, and minimum-balance rules are unchanged.
- **System accounts** are subject to the new policies only when the posting is
  otherwise permitted. If the system gate refuses the posting, that error is
  returned before any policy check.
- A caller sending `source: "closing"` through `journal.record_entry` is a
  standard posting: it does not bypass the period lock or any policy.

## Metadata

Account metadata is stored in the existing `MetadataJson jsonb` column with its
GIN index. Create echoes the request text; list returns PostgreSQL's canonical
`jsonb::text`; both parse to the same object. Metadata is not part of the v3
hash preimage. Filtering is containment (`@>`).

## Hash and rollback

Account policy and metadata fields are never part of the v3 hash preimage, so
the golden corpus is unchanged. Migration `0007_account_policies.sql` is
forward-only; redeploy the previous binary to ignore the columns, or correct
policy values in place with `accounts.update_account`.
