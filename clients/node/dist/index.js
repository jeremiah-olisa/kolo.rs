'use strict';

/**
 * Ergonomic wrapper over the napi-generated native module.
 *
 * The native binding rejects with a normal `Error` whose message is prefixed
 * with `kolo:<code>:`. This wrapper strips that prefix and sets `error.code`,
 * so callers get a plain JavaScript error with the stable ledger code and an
 * unchanged message. It also exposes `isKoloError` for narrowing.
 */

const native = require('../index.js');

const ERROR_PREFIX = /^kolo:([a-z_]+):([\s\S]*)$/;

function enrich(error) {
  if (!(error instanceof Error)) return error;
  const match = ERROR_PREFIX.exec(error.message);
  if (match) {
    error.code = match[1];
    error.message = match[2];
  }
  return error;
}

const NativeKoloLedger = native.KoloLedger;

/** A live in-process Kolo ledger. */
class KoloLedger {
  #native;

  /** @param {object} nativeLedger */
  constructor(nativeLedger) {
    this.#native = nativeLedger;
  }

  /** Connect to PostgreSQL and build the same ledger the HTTP server uses. */
  static async open(config) {
    try {
      return new KoloLedger(await NativeKoloLedger.open(config));
    } catch (error) {
      throw enrich(error);
    }
  }

  /** Dispatch one operation; returns its JSON result. */
  async call(operation, request) {
    try {
      return await this.#native.call(operation, request);
    } catch (error) {
      throw enrich(error);
    }
  }

  /** Status, feature profile, policy and registered operation names. */
  async health() {
    try {
      return await this.#native.health();
    } catch (error) {
      throw enrich(error);
    }
  }

  /** Registered operation names, sorted. */
  operations() {
    return this.#native.operations();
  }

  /** Drop the ledger handle and release its Postgres pool. Idempotent. */
  close() {
    this.#native.close();
  }
}

/**
 * True when an error came from the ledger and carries a stable `code`.
 * @param {unknown} value
 * @returns {value is Error & { code: string }}
 */
function isKoloError(value) {
  return (
    value instanceof Error &&
    typeof /** @type {{ code?: unknown }} */ (value).code === 'string'
  );
}

module.exports = { KoloLedger, isKoloError, version: native.version };
