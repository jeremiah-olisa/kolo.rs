/**
 * Wire-level scalar and payload types published by the Kolo OpenAPI document
 * (`openapi.json`, OpenAPI 3.1.0) and `docs/API-REFERENCE.md`.
 */

/**
 * Exact decimal money string with 8 fractional digits, e.g. `"10.00000000"`.
 *
 * Money is **always** a string on the wire. It is never a JavaScript `number`:
 * binary floating point cannot represent the ledger's fixed-point amounts.
 */
export type Money = string;

/** Compiled form of the `Money` pattern from the OpenAPI `Money` schema. */
export const KOLO_MONEY_PATTERN = /^-?[0-9]+\.[0-9]{8}$/;

/** UTC instant, ISO 8601 with fractional seconds. */
export type Timestamp = string;

/** Opaque pagination cursor. Pass it back unchanged; do not parse it. */
export type Cursor = string;

/** The single transport error envelope: `{ "code": string, "message": string }`. */
export interface KoloErrorEnvelope {
  code: string;
  message: string;
}

/** Runtime feature flags reported by `GET /health`. */
export interface KoloHealthFeatures {
  profile: Record<string, boolean>;
  disabled: string[];
  degraded: boolean;
  multi_tenant: boolean;
  allow_delegated_authz: boolean;
}

/** Policy flags reported by `GET /health`. */
export interface KoloHealthPolicy {
  allow_system_account_posting: boolean;
  include_error_details: boolean;
  require_distinct_approver: boolean;
  approver_permission: string;
}

/** Ledger readiness payload returned by `GET /health`. */
export interface KoloHealth {
  /** `degraded` means at least one runtime feature is disabled. */
  status: "ok" | "degraded";
  features: KoloHealthFeatures;
  policy: KoloHealthPolicy;
  /** Registered operation names, sorted. */
  operations: string[];
}
