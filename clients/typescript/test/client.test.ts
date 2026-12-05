import test from "node:test";
import assert from "node:assert/strict";

import {
  KOLO_ERROR_CODES,
  KOLO_ERROR_STATUS,
  KOLO_OPERATIONS,
  KoloApiError,
  KoloClient,
  isKoloApiError,
} from "../dist/index.js";
import type {
  KoloErrorCode,
  KoloFetch,
  KoloFetchResponse,
  KoloHealth,
  KoloOperation,
  Money,
} from "../dist/index.js";

// ---------------------------------------------------------------------------
// Compile-time contract checks. `npm test` runs `tsc -p tsconfig.test.json`
// before the tests, so a failure here fails the build.
// ---------------------------------------------------------------------------

type Assert<T extends true> = T;
type Equals<A, B> =
  (<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2 ? true : false;

/** The generated operation tuple has exactly 28 members. */
type OperationCount = Assert<Equals<(typeof KOLO_OPERATIONS)["length"], 28>>;
/** The generated error catalogue has exactly 11 members. */
type ErrorCodeCount = Assert<Equals<(typeof KOLO_ERROR_CODES)["length"], 11>>;
/** The operation union is closed: only registered names are assignable. */
type OperationIsClosed = Assert<Equals<KoloOperation, (typeof KOLO_OPERATIONS)[number]>>;
/** Money is a string and never a number. */
type MoneyIsString = Assert<Equals<Money, string>>;

const sampleOperation: KoloOperation = "journal.record_entry";
const sampleMoney: Money = "10.00000000";
void sampleOperation;
void sampleMoney;
// @ts-expect-error money is never a number
const moneyCannotBeNumber: Money = 10;
// @ts-expect-error unregistered operations are rejected at compile time
const unknownOperation: KoloOperation = "accounts.delete_account";
void moneyCannotBeNumber;
void unknownOperation;

type _Checks = [OperationCount, ErrorCodeCount, OperationIsClosed, MoneyIsString];

// ---------------------------------------------------------------------------
// Test doubles
// ---------------------------------------------------------------------------

interface CapturedCall {
  url: string;
  method: string | undefined;
  headers: Record<string, string>;
  body: string | undefined;
}

function jsonResponse(body: unknown, status = 200): KoloFetchResponse {
  const text = typeof body === "string" ? body : JSON.stringify(body);
  return {
    ok: status >= 200 && status < 300,
    status,
    statusText: "",
    text: async () => text,
  };
}

function stubFetch(
  handler: (call: CapturedCall) => KoloFetchResponse | Promise<KoloFetchResponse>,
): { fetch: KoloFetch; calls: CapturedCall[] } {
  const calls: CapturedCall[] = [];
  const fetch: KoloFetch = async (url, init) => {
    const call: CapturedCall = {
      url,
      method: init?.method,
      headers: init?.headers ?? {},
      body: init?.body,
    };
    calls.push(call);
    return handler(call);
  };
  return { fetch, calls };
}

function hangingFetch(): KoloFetch {
  return (_url, init) =>
    new Promise<KoloFetchResponse>((_resolve, reject) => {
      const signal = init?.signal;
      const fail = (): void => {
        const error = new Error("The operation was aborted");
        error.name = "AbortError";
        reject(error);
      };
      if (signal?.aborted) {
        fail();
        return;
      }
      signal?.addEventListener("abort", fail, { once: true });
    });
}

const HEALTH_PAYLOAD: KoloHealth = {
  status: "ok",
  features: {
    profile: { default: true },
    disabled: [],
    degraded: false,
    multi_tenant: false,
    allow_delegated_authz: false,
  },
  policy: {
    allow_system_account_posting: false,
    include_error_details: true,
    require_distinct_approver: false,
    approver_permission: "finance.journal.approve",
  },
  operations: [...KOLO_OPERATIONS],
};

// ---------------------------------------------------------------------------
// Request construction
// ---------------------------------------------------------------------------

test("call builds POST /ops/{operation} against baseUrl", async () => {
  const { fetch, calls } = stubFetch(() => jsonResponse({ ok: true }));
  const client = new KoloClient({ baseUrl: "http://localhost:8080/", fetch });

  await client.call("journal.record_entry", { reference: "INV-1" });

  assert.equal(calls.length, 1);
  assert.equal(calls[0]?.url, "http://localhost:8080/ops/journal.record_entry");
  assert.equal(calls[0]?.method, "POST");
  assert.equal(calls[0]?.headers["content-type"], "application/json");
  assert.equal(calls[0]?.headers.accept, "application/json");
  assert.deepEqual(JSON.parse(calls[0]?.body ?? "null"), { reference: "INV-1" });
});

test("call sends an empty object when no body is supplied", async () => {
  const { fetch, calls } = stubFetch(() => jsonResponse({ ok: true }));
  const client = new KoloClient({ baseUrl: "http://localhost:8080", fetch });

  await client.call("books.list");

  assert.deepEqual(JSON.parse(calls[0]?.body ?? "null"), {});
});

test("bearer token is sent when configured and omitted when not", async () => {
  const withToken = stubFetch(() => jsonResponse({}));
  await new KoloClient({
    baseUrl: "http://localhost:8080",
    token: "test-token",
    fetch: withToken.fetch,
  }).call("accounts.get_balance", { code: "1000" });
  assert.equal(withToken.calls[0]?.headers.authorization, "Bearer test-token");

  const withoutToken = stubFetch(() => jsonResponse({}));
  await new KoloClient({
    baseUrl: "http://localhost:8080",
    fetch: withoutToken.fetch,
  }).call("accounts.get_balance", { code: "1000" });
  assert.equal(withoutToken.calls[0]?.headers.authorization, undefined);
});

test("constructor rejects a missing baseUrl and missing fetch", () => {
  assert.throws(() => new KoloClient({ baseUrl: "" }), TypeError);
  assert.throws(
    () => new KoloClient({ baseUrl: "http://localhost:8080", fetch: "nope" as never }),
    TypeError,
  );
});

test("health uses GET /health and parses the readiness payload", async () => {
  const { fetch, calls } = stubFetch(() => jsonResponse(HEALTH_PAYLOAD));
  const client = new KoloClient({ baseUrl: "http://localhost:8080", fetch });

  const health = await client.health();

  assert.equal(calls[0]?.url, "http://localhost:8080/health");
  assert.equal(calls[0]?.method, "GET");
  assert.equal(calls[0]?.headers.authorization, undefined);
  assert.deepEqual(health, HEALTH_PAYLOAD);
});

// ---------------------------------------------------------------------------
// Error envelope
// ---------------------------------------------------------------------------

test("every published error code parses into KoloApiError", async () => {
  assert.equal(KOLO_ERROR_CODES.length, 11);

  for (const code of KOLO_ERROR_CODES) {
    const message = `message for ${code}`;
    const { fetch } = stubFetch(() =>
      jsonResponse({ code, message }, KOLO_ERROR_STATUS[code]),
    );
    const client = new KoloClient({ baseUrl: "http://localhost:8080", fetch });

    await assert.rejects(client.call("books.list"), (error: unknown) => {
      assert.ok(error instanceof KoloApiError, `${code}: expected KoloApiError`);
      assert.ok(error instanceof Error, `${code}: expected Error`);
      assert.equal(isKoloApiError(error), true);
      assert.equal(error.code, code);
      assert.equal(error.message, message);
      assert.equal(error.status, KOLO_ERROR_STATUS[code]);
      assert.deepEqual(error.body, { code, message });
      assert.equal(typeof error.code, "string");
      return true;
    });
  }
});

test("retry policy matches the catalogue", async () => {
  const cases: Array<[KoloErrorCode, string]> = [
    ["validation_failed", "no"],
    ["permission_denied", "no"],
    ["configuration_invalid", "no"],
    ["not_found", "no"],
    ["conflict", "conditional"],
    ["period_locked", "no"],
    ["integrity_violation", "no"],
    ["store_error", "yes"],
    ["timeout", "yes"],
    ["serialization_error", "no"],
    ["unauthorized", "conditional"],
  ];

  for (const [code, policy] of cases) {
    const { fetch } = stubFetch(() => jsonResponse({ code, message: "x" }, 500));
    const client = new KoloClient({ baseUrl: "http://localhost:8080", fetch });
    await assert.rejects(client.call("books.list"), (error: unknown) => {
      assert.ok(error instanceof KoloApiError);
      assert.equal(error.retryPolicy, policy);
      return true;
    });
  }
});

test("unknown error codes and opaque bodies never leak a bare string", async () => {
  const unknownCode = stubFetch(() =>
    jsonResponse({ code: "rate_limited", message: "slow down" }, 429),
  );
  await assert.rejects(
    new KoloClient({ baseUrl: "http://localhost:8080", fetch: unknownCode.fetch }).call(
      "books.list",
    ),
    (error: unknown) => {
      assert.ok(error instanceof KoloApiError);
      assert.equal(error.code, "unknown_error");
      assert.equal(error.status, 429);
      assert.deepEqual(error.body, { code: "rate_limited", message: "slow down" });
      assert.equal(error.retryPolicy, "no");
      return true;
    },
  );

  const opaque = stubFetch(() => jsonResponse("<html>bad gateway</html>", 502));
  await assert.rejects(
    new KoloClient({ baseUrl: "http://localhost:8080", fetch: opaque.fetch }).call(
      "books.list",
    ),
    (error: unknown) => {
      assert.ok(error instanceof KoloApiError);
      assert.equal(error.code, "unknown_error");
      assert.equal(error.status, 502);
      assert.equal(error.body, "<html>bad gateway</html>");
      return true;
    },
  );
});

test("invalid JSON in a 200 response is a serialization_error", async () => {
  const { fetch } = stubFetch(() => jsonResponse("not json", 200));
  const client = new KoloClient({ baseUrl: "http://localhost:8080", fetch });

  await assert.rejects(client.call("books.list"), (error: unknown) => {
    assert.ok(error instanceof KoloApiError);
    assert.equal(error.code, "serialization_error");
    assert.equal(error.status, 200);
    return true;
  });
});

test("an empty 200 response resolves to undefined", async () => {
  const { fetch } = stubFetch(() => jsonResponse("", 200));
  const client = new KoloClient({ baseUrl: "http://localhost:8080", fetch });

  assert.equal(await client.call("books.list"), undefined);
});

// ---------------------------------------------------------------------------
// Abort and timeout
// ---------------------------------------------------------------------------

test("timeout aborts the request and throws KoloApiError(timeout)", async () => {
  const client = new KoloClient({
    baseUrl: "http://localhost:8080",
    fetch: hangingFetch(),
    timeoutMs: 20,
  });

  await assert.rejects(client.call("books.list"), (error: unknown) => {
    assert.ok(error instanceof KoloApiError);
    assert.equal(error.code, "timeout");
    assert.equal(error.status, 0);
    assert.equal(error.retryPolicy, "yes");
    return true;
  });
});

test("an AbortSignal aborts the in-flight request", async () => {
  const controller = new AbortController();
  const client = new KoloClient({
    baseUrl: "http://localhost:8080",
    fetch: hangingFetch(),
  });

  const pending = client.call("books.list", {}, { signal: controller.signal });
  setTimeout(() => controller.abort(), 10);

  await assert.rejects(pending, (error: unknown) => {
    assert.ok(error instanceof Error, "abort must not throw a bare string");
    assert.equal((error as Error).name, "AbortError");
    return true;
  });
});

test("an already-aborted signal fails before fetch is called", async () => {
  const controller = new AbortController();
  controller.abort();
  let called = false;
  const fetch: KoloFetch = async () => {
    called = true;
    return jsonResponse({});
  };

  const client = new KoloClient({ baseUrl: "http://localhost:8080", fetch });
  await assert.rejects(
    client.call("books.list", {}, { signal: controller.signal }),
    (error: unknown) => {
      assert.ok(error instanceof Error);
      assert.equal((error as Error).name, "AbortError");
      return true;
    },
  );
  assert.equal(called, false);
});

// ---------------------------------------------------------------------------
// Operation registry
// ---------------------------------------------------------------------------

test("operation registry has 28 unique names covering every prefix", () => {
  assert.equal(KOLO_OPERATIONS.length, 28);
  assert.equal(new Set(KOLO_OPERATIONS).size, 28);

  const prefixes = new Set(KOLO_OPERATIONS.map((name) => name.split(".")[0]));
  assert.deepEqual(
    [...prefixes].sort(),
    ["accounts", "audit", "books", "closing", "journal", "periods", "reporting"],
  );
});
