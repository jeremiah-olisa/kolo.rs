'use strict';

/**
 * Loader for the Kolo ledger native binding.
 *
 * Prebuilds ship inside this package as
 * `kolo-node.<platform>-<arch>.node`, so installing never needs a Rust
 * toolchain. Only the platforms listed in `SUPPORTED` are built today.
 */

const { existsSync } = require('node:fs');
const { join } = require('node:path');

const SUPPORTED = [
  'darwin-arm64',
  'darwin-x64',
  'linux-x64-gnu',
  'linux-arm64-gnu',
];

const { platform, arch } = process;
const libc = platform === 'linux' && process.report?.getReport?.().header?.glibcVersionRuntime
  ? 'gnu'
  : undefined;

function candidates() {
  const base = `${platform}-${arch}`;
  const list = [base];
  if (platform === 'linux' && libc) list.push(`${base}-${libc}`);
  if (platform === 'linux') list.push(`${base}-musl`);
  return list;
}

function load() {
  const tried = [];
  for (const candidate of candidates()) {
    const file = join(__dirname, `kolo-node.${candidate}.node`);
    tried.push(file);
    if (existsSync(file)) {
      return require(file);
    }
  }
  const supported = SUPPORTED.join(', ');
  const error = new Error(
    `kolo-ledger: no native binding for ${platform}-${arch}. ` +
      `Supported platforms: ${supported}. ` +
      `Tried: ${tried.join(', ')}. ` +
      'Rebuild from source with `npm run build`, or use the HTTP client ' +
      '(clients/typescript) from a non-Node language or an unsupported host.',
  );
  error.code = 'KOLO_NATIVE_BINDING_NOT_FOUND';
  throw error;
}

module.exports = load();
