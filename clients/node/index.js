'use strict';

/**
 * Loader for the Kolo ledger native binding.
 *
 * Prebuilds ship inside this package as `kolo-node.<platform>-<arch>.node`,
 * so installing never needs a Rust toolchain. The map below is the complete
 * set produced by `.github/workflows/node-binding.yml`; every entry is packed
 * into the same tarball.
 */

const { existsSync } = require('node:fs');
const { join } = require('node:path');

const BINDINGS = {
  'darwin-arm64': 'kolo-node.darwin-arm64.node',
  'darwin-x64': 'kolo-node.darwin-x64.node',
  'linux-x64': 'kolo-node.linux-x64-gnu.node',
  'linux-arm64': 'kolo-node.linux-arm64-gnu.node',
};

const key = `${process.platform}-${process.arch}`;
const supported = Object.keys(BINDINGS).join(', ');
const filename = BINDINGS[key];

if (!filename) {
  const error = new Error(
    `kolo-ledger: no native binding for ${key}. ` +
      `Supported platforms: ${supported}. ` +
      'Rebuild from source with `npm run build`, or use the HTTP client ' +
      '(clients/typescript) from a non-Node language or an unsupported host.',
  );
  error.code = 'KOLO_NATIVE_BINDING_NOT_FOUND';
  throw error;
}

const file = join(__dirname, filename);
if (!existsSync(file)) {
  const error = new Error(
    `kolo-ledger: ${filename} is missing for ${key}. ` +
      `This package should contain: ${Object.values(BINDINGS).join(', ')}. ` +
      'Reinstall the package, or rebuild from source with `npm run build`.',
  );
  error.code = 'KOLO_NATIVE_BINDING_NOT_FOUND';
  throw error;
}

module.exports = require(file);
