// AUTO-GENERATED from openapi.json by scripts/generate-operations.mjs.
// Do not edit by hand; run `npm run generate` from clients/typescript.
// openapi: 3.1.0 | info.version: 0.1.0

/** Every operation registered under POST /ops/{operation}. 28 members. */
export const KOLO_OPERATIONS = [
  "accounts.create_account",
  "accounts.get_account_balance",
  "accounts.get_balance",
  "accounts.get_book_balance",
  "accounts.list_accounts",
  "accounts.update_account",
  "audit.verify_chain",
  "audit.verify_integrity",
  "audit.verify_snapshots",
  "books.create",
  "books.list",
  "books.reconcile",
  "closing.close_period",
  "journal.entry_reference",
  "journal.next_sequence_number",
  "journal.record_entry",
  "journal.reverse_entry",
  "journal.validate_entry",
  "periods.ensure",
  "periods.ensure_future",
  "periods.is_locked",
  "periods.lock",
  "periods.unlock",
  "reporting.export_csv",
  "reporting.general_ledger",
  "reporting.journal_entry_detail",
  "reporting.list_journal_entries",
  "reporting.trial_balance",
] as const;

/** Name of a Kolo ledger operation accepted by {@link KoloClient.call}. */
export type KoloOperation = (typeof KOLO_OPERATIONS)[number];

/** Whether an operation mutates the ledger ("write") or only reads it ("read"). */
export type KoloOperationKind = "read" | "write";

/** Operation kind as published by the OpenAPI `x-kolo-kind` extension. */
export const KOLO_OPERATION_KINDS = {
  "accounts.create_account": "write",
  "accounts.get_account_balance": "read",
  "accounts.get_balance": "read",
  "accounts.get_book_balance": "read",
  "accounts.list_accounts": "read",
  "accounts.update_account": "write",
  "audit.verify_chain": "write",
  "audit.verify_integrity": "write",
  "audit.verify_snapshots": "write",
  "books.create": "write",
  "books.list": "read",
  "books.reconcile": "read",
  "closing.close_period": "write",
  "journal.entry_reference": "read",
  "journal.next_sequence_number": "read",
  "journal.record_entry": "write",
  "journal.reverse_entry": "write",
  "journal.validate_entry": "write",
  "periods.ensure": "write",
  "periods.ensure_future": "write",
  "periods.is_locked": "read",
  "periods.lock": "write",
  "periods.unlock": "write",
  "reporting.export_csv": "write",
  "reporting.general_ledger": "read",
  "reporting.journal_entry_detail": "read",
  "reporting.list_journal_entries": "read",
  "reporting.trial_balance": "read",
} as const satisfies Record<KoloOperation, KoloOperationKind>;
