'use strict';

/**
 * Append the hand-written package types to the napi-generated declaration.
 *
 * `napi build --dts` rewrites index.d.ts from the Rust surface, which knows
 * nothing about the JavaScript wrapper's `isKoloError` helper or the `code`
 * property it adds. This script runs after the build and keeps the two in
 * sync. It is idempotent.
 */

const { readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');

const file = join(__dirname, '..', 'index.d.ts');
const marker = '/** A ledger failure carrying a stable machine-readable `code`. */';

const wrapperTypes = `
${marker}
export interface KoloError extends Error {
  /** Stable ledger code, e.g. \`validation_failed\`, \`not_found\`. */
  code: string
}

/** True when \`value\` is a ledger error carrying a stable \`code\`. */
export declare function isKoloError(value: unknown): value is KoloError
`;

const current = readFileSync(file, 'utf8');
if (!current.includes(marker)) {
  writeFileSync(file, `${current.trimEnd()}\n${wrapperTypes}`);
}
