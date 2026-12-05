import { KOLO_OPERATIONS } from "./operations.js";
import type { KoloOperation } from "./operations.js";
import { KoloApiError, isKoloErrorCode } from "./errors.js";
import type { KoloHealth } from "./types.js";

/** Minimal response shape the client needs; satisfied by the global `Response`. */
export interface KoloFetchResponse {
  readonly ok: boolean;
  readonly status: number;
  readonly statusText?: string;
  text(): Promise<string>;
}

/** Subset of `RequestInit` used by the client. */
export interface KoloFetchInit {
  method?: string;
  headers?: Record<string, string>;
  body?: string;
  signal?: AbortSignal;
}

/**
 * Fetch-compatible function. `globalThis.fetch` (Node 18+) satisfies it, and
 * tests can pass a stub without any network access.
 */
export type KoloFetch = (input: string, init?: KoloFetchInit) => Promise<KoloFetchResponse>;

/** Per-request abort and timeout controls. */
export interface KoloRequestOptions {
  /** Aborting this signal aborts the request. */
  signal?: AbortSignal;
  /**
   * Abort the request after this many milliseconds. On expiry the client
   * throws a {@link KoloApiError} with `code: "timeout"` and `status: 0`.
   */
  timeoutMs?: number;
}

/** Constructor options for {@link KoloClient}. */
export interface KoloClientOptions extends KoloRequestOptions {
  /** Ledger base URL, e.g. `http://localhost:8080`. A trailing slash is ignored. */
  baseUrl: string;
  /** Bearer token carrying `sub`, `org`, `permissions` and `exp`. */
  token?: string;
  /** Fetch implementation; defaults to `globalThis.fetch`. */
  fetch?: KoloFetch;
  /** Extra headers merged into every request. */
  headers?: Record<string, string>;
}

const INVALID_JSON = Symbol("invalid-json");

function parseJson(text: string): unknown | typeof INVALID_JSON {
  if (text.trim() === "") return undefined;
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return INVALID_JSON;
  }
}

function isErrorEnvelope(value: unknown): value is { code: string; message: string } {
  if (typeof value !== "object" || value === null) return false;
  const candidate = value as { code?: unknown; message?: unknown };
  return typeof candidate.code === "string" && typeof candidate.message === "string";
}

/** Convert an abort reason (which may be any value) into an `Error`. */
function toAbortError(signal: AbortSignal): Error {
  const reason: unknown = signal.reason;
  if (reason instanceof Error) return reason;
  const error = new Error("The operation was aborted");
  error.name = "AbortError";
  return error;
}

/**
 * Client for the Kolo ledger operation registry.
 *
 * Every operation is a `POST /ops/{operation}`; `GET /health` is unauthenticated.
 * Zero runtime dependencies: it uses the Node 18+ global `fetch` unless a
 * replacement is supplied.
 *
 * @example
 * ```ts
 * const kolo = new KoloClient({ baseUrl: "http://localhost:8080", token });
 * const balance = await kolo.call<{ balance: string }>(
 *   "accounts.get_account_balance",
 *   { code: "1000", currency: "NGN" },
 * );
 * ```
 */
export class KoloClient {
  /** Normalised base URL without a trailing slash. */
  readonly baseUrl: string;

  readonly #token: string | undefined;
  readonly #fetch: KoloFetch;
  readonly #headers: Record<string, string>;
  readonly #defaultSignal: AbortSignal | undefined;
  readonly #defaultTimeoutMs: number | undefined;

  constructor(options: KoloClientOptions) {
    if (typeof options?.baseUrl !== "string" || options.baseUrl.trim() === "") {
      throw new TypeError("KoloClient: baseUrl is required (e.g. http://localhost:8080)");
    }

    const fetchImpl =
      options.fetch ?? (globalThis as { fetch?: KoloFetch }).fetch;
    if (typeof fetchImpl !== "function") {
      throw new TypeError(
        "KoloClient: no fetch implementation available; use Node 18+ or pass `fetch`",
      );
    }

    this.baseUrl = options.baseUrl.replace(/\/+$/, "");
    this.#token = options.token;
    this.#fetch = fetchImpl;
    this.#headers = { ...options.headers };
    this.#defaultSignal = options.signal;
    this.#defaultTimeoutMs = options.timeoutMs;
  }

  /**
   * Invoke `POST /ops/{operation}` and return the decoded JSON result.
   *
   * @param operation One of the 28 registered operation names.
   * @param body Operation-specific request body (generic JSON object).
   * @param options Per-call abort/timeout controls; override the constructor defaults.
   */
  async call<T = unknown>(
    operation: KoloOperation,
    body?: unknown,
    options?: KoloRequestOptions,
  ): Promise<T> {
    if (typeof operation !== "string" || operation.trim() === "") {
      throw new TypeError("KoloClient.call: operation is required");
    }
    const result = await this.#request(
      "POST",
      `/ops/${encodeURIComponent(operation)}`,
      body === undefined ? {} : body,
      options,
    );
    return result as T;
  }

  /** Read ledger readiness from `GET /health` (no bearer token required). */
  async health(options?: KoloRequestOptions): Promise<KoloHealth> {
    return (await this.#request("GET", "/health", undefined, options)) as KoloHealth;
  }

  async #request(
    method: "GET" | "POST",
    path: string,
    body: unknown,
    options: KoloRequestOptions | undefined,
  ): Promise<unknown> {
    const externalSignal = options?.signal ?? this.#defaultSignal;
    if (externalSignal?.aborted) {
      throw toAbortError(externalSignal);
    }

    const timeoutMs = options?.timeoutMs ?? this.#defaultTimeoutMs;
    const hasTimeout =
      typeof timeoutMs === "number" && Number.isFinite(timeoutMs) && timeoutMs > 0;

    const controller = new AbortController();
    let timedOut = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const onExternalAbort = (): void => {
      controller.abort();
    };

    if (externalSignal) {
      externalSignal.addEventListener("abort", onExternalAbort, { once: true });
    }
    if (hasTimeout) {
      timer = setTimeout(() => {
        timedOut = true;
        controller.abort();
      }, timeoutMs);
      // Do not keep the event loop alive just for the timeout bookkeeping.
      if (typeof timer === "object" && timer !== null && "unref" in timer) {
        (timer as { unref(): void }).unref();
      }
    }

    const headers: Record<string, string> = {
      accept: "application/json",
      ...this.#headers,
    };
    if (this.#token) {
      headers.authorization = `Bearer ${this.#token}`;
    }

    let payload: string | undefined;
    if (body !== undefined) {
      headers["content-type"] = "application/json";
      payload = JSON.stringify(body);
    }

    try {
      const response = await this.#fetch(`${this.baseUrl}${path}`, {
        method,
        headers,
        body: payload,
        signal: controller.signal,
      });

      const text = await response.text();
      const parsed = parseJson(text);

      if (!response.ok) {
        if (parsed !== INVALID_JSON && isErrorEnvelope(parsed)) {
          const code = isKoloErrorCode(parsed.code) ? parsed.code : "unknown_error";
          throw new KoloApiError(code, parsed.message, response.status, parsed);
        }
        const fallbackMessage =
          text.trim() !== ""
            ? text.trim().slice(0, 500)
            : response.statusText || `HTTP ${response.status}`;
        throw new KoloApiError(
          "unknown_error",
          fallbackMessage,
          response.status,
          parsed === INVALID_JSON ? text : parsed,
        );
      }

      if (parsed === INVALID_JSON) {
        throw new KoloApiError(
          "serialization_error",
          "response body was not valid JSON",
          response.status,
          text,
        );
      }
      return parsed;
    } catch (error) {
      if (timedOut) {
        throw new KoloApiError(
          "timeout",
          `request timed out after ${timeoutMs} ms`,
          0,
          undefined,
          { cause: error },
        );
      }
      if (error instanceof KoloApiError) throw error;
      if (externalSignal?.aborted) throw toAbortError(externalSignal);
      // Never surface a bare string (or any non-Error) to the caller.
      throw error instanceof Error ? error : new Error(String(error));
    } finally {
      if (timer !== undefined) clearTimeout(timer);
      if (externalSignal) {
        externalSignal.removeEventListener("abort", onExternalAbort);
      }
    }
  }
}

export { KOLO_OPERATIONS };
export type { KoloOperation };
