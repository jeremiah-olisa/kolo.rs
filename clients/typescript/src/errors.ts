/**
 * Error surface for the Kolo ledger API.
 *
 * Source of truth: `docs/ERROR-CATALOGUE.md` (11 codes: 10 domain variants plus
 * the transport-only `unauthorized`). Every failure that crosses the HTTP
 * boundary carries exactly one machine code and one HTTP status; clients branch
 * on `code`, never on message text.
 */

/** Every stable machine-readable error code published by the ledger. */
export const KOLO_ERROR_CODES = [
  "validation_failed",
  "permission_denied",
  "configuration_invalid",
  "not_found",
  "conflict",
  "period_locked",
  "integrity_violation",
  "store_error",
  "timeout",
  "serialization_error",
  "unauthorized",
] as const;

/** Stable machine-readable error code. Branch on this, never on `message`. */
export type KoloErrorCode = (typeof KOLO_ERROR_CODES)[number];

/** HTTP status the ledger pairs with each code. */
export const KOLO_ERROR_STATUS: Readonly<Record<KoloErrorCode, number>> = {
  validation_failed: 400,
  permission_denied: 403,
  configuration_invalid: 500,
  not_found: 404,
  conflict: 409,
  period_locked: 422,
  integrity_violation: 500,
  store_error: 500,
  timeout: 503,
  serialization_error: 400,
  unauthorized: 401,
};

/**
 * Retry guidance from `docs/ERROR-CATALOGUE.md`:
 * `no` — fixing the request or configuration is required;
 * `conditional` — safe only for idempotent replay or after a token refresh;
 * `yes` — retry with capped exponential backoff and jitter.
 */
export type KoloRetryPolicy = "no" | "conditional" | "yes";

/** Retry guidance keyed by error code. */
export const KOLO_ERROR_RETRY_POLICY: Readonly<Record<KoloErrorCode, KoloRetryPolicy>> = {
  validation_failed: "no",
  permission_denied: "no",
  configuration_invalid: "no",
  not_found: "no",
  conflict: "conditional",
  period_locked: "no",
  integrity_violation: "no",
  store_error: "yes",
  timeout: "yes",
  serialization_error: "no",
  unauthorized: "conditional",
};

/** True when `value` is one of the 11 published error codes. */
export function isKoloErrorCode(value: unknown): value is KoloErrorCode {
  return typeof value === "string" && (KOLO_ERROR_CODES as readonly string[]).includes(value);
}

/**
 * Code reported when a response is not a valid Kolo error envelope, or the
 * ledger sent a code this client does not know yet. The raw payload is kept in
 * {@link KoloApiError.body} so it can be inspected.
 */
export type KoloUnknownErrorCode = "unknown_error";

/** Options accepted by {@link KoloApiError}. */
export interface KoloApiErrorOptions {
  cause?: unknown;
}

/**
 * A non-2xx response, an unparseable success body, or a client-side timeout.
 *
 * `status` is the HTTP status that was received. Client-side timeouts use
 * `status: 0` because no response was received. `body` is the decoded JSON
 * envelope when one was present, otherwise the raw response text.
 */
export class KoloApiError extends Error {
  /** Machine code to branch on. */
  readonly code: KoloErrorCode | KoloUnknownErrorCode;
  /** HTTP status of the response, or `0` for a client-side timeout before any response. */
  readonly status: number;
  /** Decoded error envelope, raw response text, or `undefined` when there was no body. */
  readonly body: unknown;

  constructor(
    code: KoloErrorCode | KoloUnknownErrorCode,
    message: string,
    status: number,
    body: unknown,
    options?: KoloApiErrorOptions,
  ) {
    super(message, options as ErrorOptions | undefined);
    this.name = "KoloApiError";
    this.code = code;
    this.status = status;
    this.body = body;
  }

  /** Retry guidance for {@link code}, or `"no"` for unknown codes. */
  get retryPolicy(): KoloRetryPolicy {
    return isKoloErrorCode(this.code) ? KOLO_ERROR_RETRY_POLICY[this.code] : "no";
  }
}

/** True when `value` is a {@link KoloApiError}. */
export function isKoloApiError(value: unknown): value is KoloApiError {
  return value instanceof KoloApiError;
}
