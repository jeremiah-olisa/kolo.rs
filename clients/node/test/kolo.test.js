'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const { randomUUID } = require('node:crypto');
const { spawn } = require('node:child_process');
const { existsSync } = require('node:fs');
const { join } = require('node:path');
const net = require('node:net');
const { performance } = require('node:perf_hooks');

const { KoloLedger, isKoloError } = require('../dist/index.js');

const DATABASE_URL =
  process.env.KOLO_TEST_DATABASE_URL ||
  'postgres://postgres:postgres@127.0.0.1:5439/kolo_test';
const HMAC_KEY_BASE64 =
  process.env.KOLO_TEST_HMAC_KEY ||
  Buffer.from('kolo-node-test-hmac-key-32-bytes!!').toString('base64');
const SCHEMA = process.env.KOLO_TEST_SCHEMA || 'finance';

function unique(prefix) {
  return `${prefix}-${randomUUID()}`.toUpperCase();
}

function configFor(organisationId) {
  return {
    databaseUrl: DATABASE_URL,
    schema: SCHEMA,
    organisationId,
    hmacKeyBase64: HMAC_KEY_BASE64,
    keyId: 'node-test',
    bookScopedBalanceChecks: true,
  };
}

async function openLedger() {
  return KoloLedger.open(configFor(randomUUID()));
}

async function createBook(ledger) {
  const result = await ledger.call('books.create', {
    code: unique('BOOK'),
    name: 'Node binding test book',
    currency: 'NGN',
  });
  return result.book;
}

async function createAccount(ledger, type, label) {
  const result = await ledger.call('accounts.create_account', {
    code: unique(label),
    name: `${label} account`,
    account_type: type,
    currency: 'NGN',
    allow_negative_balance: true,
    allow_contra_normal_posting: true,
  });
  return result;
}

async function postBalancedEntry(ledger, bookId, debitAccountId, creditAccountId, amount) {
  return ledger.call('journal.record_entry', {
    bookId,
    reference: unique('REF'),
    description: 'balanced entry from the native binding test',
    lines: [
      { accountId: debitAccountId, amount, entryType: 'Debit' },
      { accountId: creditAccountId, amount, entryType: 'Credit' },
    ],
  });
}

test('open, post a balanced entry, read the balance and verify integrity', async () => {
  const ledger = await openLedger();
  try {
    const operations = ledger.operations();
    assert.ok(operations.includes('journal.record_entry'));
    assert.ok(operations.includes('accounts.get_balance'));
    assert.ok(operations.includes('audit.verify_integrity'));
    assert.ok(operations.length >= 27, `expected >= 27 operations, got ${operations.length}`);

    const health = await ledger.health();
    assert.equal(health.status, 'ok');
    assert.deepEqual([...health.operations].sort(), [...operations].sort());

    const book = await createBook(ledger);
    const cash = await createAccount(ledger, 'Asset', 'CASH');
    const payable = await createAccount(ledger, 'Liability', 'PAYABLE');

    const entry = await postBalancedEntry(ledger, book.id, cash.id, payable.id, '100.00');
    assert.equal(entry.lines.length, 2);
    assert.ok(entry.sequence_number >= 1);

    const balance = await ledger.call('accounts.get_balance', {
      accountId: cash.id,
      mode: 'authoritative',
    });
    assert.equal(balance.account_id, cash.id);
    assert.equal(balance.balance, '100.00000000');
    assert.equal(balance.net_debit_positive, '100.00000000');

    const integrity = await ledger.call('audit.verify_integrity', {});
    assert.deepEqual(integrity.failures, []);
    assert.ok(integrity.entries_checked >= 1);
  } finally {
    ledger.close();
  }
});

test('100 concurrent calls finish and the event-loop tick p99 stays below 20 ms', async () => {
  const ledger = await openLedger();
  try {
    const book = await createBook(ledger);
    const cash = await createAccount(ledger, 'Asset', 'CASH');
    const payable = await createAccount(ledger, 'Liability', 'PAYABLE');
    await postBalancedEntry(ledger, book.id, cash.id, payable.id, '250.00');

    const request = { accountId: cash.id, mode: 'authoritative' };
    // Warm the pool and the Tokio runtime before sampling.
    await ledger.call('accounts.get_balance', request);

    const samples = [];
    let last = performance.now();
    const sampler = setInterval(() => {
      const now = performance.now();
      samples.push(now - last);
      last = now;
    }, 1);

    const started = performance.now();
    const results = await Promise.all(
      Array.from({ length: 100 }, () => ledger.call('accounts.get_balance', request)),
    );
    const elapsed = performance.now() - started;
    clearInterval(sampler);

    assert.equal(results.length, 100);
    for (const result of results) {
      assert.equal(result.balance, '250.00000000');
    }

    samples.sort((a, b) => a - b);
    const p99 = samples[Math.min(samples.length - 1, Math.floor(samples.length * 0.99))];
    const p50 = samples[Math.floor(samples.length / 2)];
    const max = samples[samples.length - 1];

    console.log(
      `concurrency=100 elapsed_ms=${elapsed.toFixed(1)} ticks=${samples.length} ` +
        `p50_ms=${p50.toFixed(2)} p99_ms=${p99.toFixed(2)} max_ms=${max.toFixed(2)}`,
    );

    assert.ok(samples.length > 0, 'the event loop sampler produced no ticks');
    assert.ok(p99 < 20, `event-loop tick p99 was ${p99.toFixed(2)} ms (limit 20 ms)`);
  } finally {
    ledger.close();
  }
});

test('a rejected rule returns a typed code and does not crash the process', async () => {
  const ledger = await openLedger();
  try {
    const book = await createBook(ledger);
    const cash = await createAccount(ledger, 'Asset', 'CASH');
    const payable = await createAccount(ledger, 'Liability', 'PAYABLE');

    await assert.rejects(
      () =>
        ledger.call('journal.record_entry', {
          bookId: book.id,
          reference: unique('BAD'),
          description: 'unbalanced on purpose',
          lines: [
            { accountId: cash.id, amount: '10.00', entryType: 'Debit' },
            { accountId: payable.id, amount: '9.00', entryType: 'Credit' },
          ],
        }),
      (error) => {
        assert.ok(isKoloError(error), 'expected a ledger error with a code');
        assert.equal(error.code, 'validation_failed');
        assert.match(error.message, /not balanced/i);
        return true;
      },
    );

    await assert.rejects(
      () => ledger.call('does.not_exist', {}),
      (error) => {
        assert.ok(isKoloError(error));
        assert.equal(error.code, 'not_found');
        return true;
      },
    );

    // The process and the ledger are still usable after the rejected rule.
    const health = await ledger.health();
    assert.equal(health.status, 'ok');
  } finally {
    ledger.close();
  }
});

async function freePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

async function waitForHealth(baseUrl, timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`${baseUrl}/health`);
      if (response.ok) return response.json();
    } catch {
      // server not listening yet
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(`kolo-server did not become healthy at ${baseUrl}`);
}

function serverBinary() {
  const root = join(__dirname, '..', '..', '..', 'target');
  for (const candidate of [
    join(root, 'debug', 'kolo-server'),
    join(root, 'release', 'kolo-server'),
  ]) {
    if (existsSync(candidate)) return candidate;
  }
  return undefined;
}

test('one result matches the HTTP door for the same request', async (t) => {
  const binary = serverBinary();
  if (!binary) {
    t.skip('no built kolo-server binary; HTTP door comparison not feasible here');
    return;
  }

  const organisationId = randomUUID();
  const ledger = await KoloLedger.open(configFor(organisationId));
  let child;
  try {
    const book = await createBook(ledger);
    const cash = await createAccount(ledger, 'Asset', 'CASH');
    const payable = await createAccount(ledger, 'Liability', 'PAYABLE');
    await postBalancedEntry(ledger, book.id, cash.id, payable.id, '77.00');

    const port = await freePort();
    const baseUrl = `http://127.0.0.1:${port}`;
    child = spawn(binary, [], {
      env: {
        ...process.env,
        KOLO_DATABASE_URL: DATABASE_URL,
        KOLO_SCHEMA: SCHEMA,
        KOLO_ORGANISATION_ID: organisationId,
        KOLO_HMAC_KEY: HMAC_KEY_BASE64,
        KOLO_HMAC_KEY_ID: 'node-test',
        KOLO_BIND: `127.0.0.1:${port}`,
        KOLO_JOBS_ENABLED: 'false',
      },
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    let stderr = '';
    child.stderr.on('data', (chunk) => {
      stderr += chunk.toString();
    });

    await waitForHealth(baseUrl);

    const request = { accountId: cash.id, mode: 'authoritative' };
    const inProcess = await ledger.call('accounts.get_balance', request);
    const response = await fetch(`${baseUrl}/ops/accounts.get_balance`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(request),
    });
    assert.equal(response.status, 200, `HTTP door failed: ${response.status} ${stderr}`);
    const overHttp = await response.json();

    assert.deepEqual(inProcess, overHttp);
    assert.equal(overHttp.balance, '77.00000000');
  } finally {
    if (child && child.exitCode === null) {
      child.kill('SIGTERM');
      await new Promise((resolve) => child.once('exit', resolve));
    }
    ledger.close();
  }
});
