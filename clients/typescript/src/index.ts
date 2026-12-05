/**
 * `@jeremiah-olisa/kolo-client` — zero-dependency TypeScript client for the
 * Kolo ledger API. Every operation is a `POST /ops/{operation}`.
 */

export { KoloClient } from "./client.js";
export type {
  KoloClientOptions,
  KoloFetch,
  KoloFetchInit,
  KoloFetchResponse,
  KoloRequestOptions,
} from "./client.js";

export { KOLO_OPERATIONS, KOLO_OPERATION_KINDS } from "./operations.js";
export type { KoloOperation, KoloOperationKind } from "./operations.js";

export {
  KOLO_ERROR_CODES,
  KOLO_ERROR_RETRY_POLICY,
  KOLO_ERROR_STATUS,
  KoloApiError,
  isKoloApiError,
  isKoloErrorCode,
} from "./errors.js";
export type {
  KoloApiErrorOptions,
  KoloErrorCode,
  KoloRetryPolicy,
  KoloUnknownErrorCode,
} from "./errors.js";

export { KOLO_MONEY_PATTERN } from "./types.js";
export type {
  Cursor,
  KoloErrorEnvelope,
  KoloHealth,
  KoloHealthFeatures,
  KoloHealthPolicy,
  Money,
  Timestamp,
} from "./types.js";
