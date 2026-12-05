import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const wrapper = require('./index.js');

export const KoloLedger = wrapper.KoloLedger;
export const isKoloError = wrapper.isKoloError;
export const version = wrapper.version;
export default wrapper;
