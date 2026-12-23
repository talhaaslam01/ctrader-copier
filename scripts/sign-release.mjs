#!/usr/bin/env node
// Signs release checksums so the app can verify an update before installing it.
//
//   node scripts/sign-release.mjs <file.sha256>...   writes <file>.sha256.sig
//   node scripts/sign-release.mjs --new-key <key.pem>  creates a signing key
//
// The private key (Ed25519, PEM) comes from the UPDATE_SIGNING_KEY environment
// variable; in CI that is a repository secret. Signing the checksum line covers
// both the archive's contents and its name, which includes the version. Each
// signature is checked against the public key built into the app, so a wrong
// key fails the release instead of breaking updates.
import { createPrivateKey, createPublicKey, generateKeyPairSync, sign, verify } from 'node:crypto';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';

const PUBLIC_KEY = new URL('../crates/copier-core/update-public-key.pem', import.meta.url);
const args = process.argv.slice(2);

if (args[0] === '--new-key') {
  const out = args[1];
  if (!out) throw new Error('usage: sign-release.mjs --new-key <key.pem>');
  if (existsSync(out)) throw new Error(`${out} already exists`);
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  writeFileSync(out, privateKey.export({ type: 'pkcs8', format: 'pem' }), { mode: 0o600 });
  writeFileSync(PUBLIC_KEY, publicKey.export({ type: 'spki', format: 'pem' }));
  console.log(`Private key: ${out} (keep a backup; never commit it)\nPublic key: ${PUBLIC_KEY.pathname}`);
} else {
  const pem = process.env.UPDATE_SIGNING_KEY;
  if (!pem) throw new Error('UPDATE_SIGNING_KEY is not set');
  if (args.length === 0) throw new Error('nothing to sign');
  const key = createPrivateKey(pem);
  const appKey = createPublicKey(readFileSync(PUBLIC_KEY));
  for (const file of args) {
    const data = readFileSync(file);
    const signature = sign(null, data, key);
    if (!verify(null, data, appKey, signature)) throw new Error('UPDATE_SIGNING_KEY does not match crates/copier-core/update-public-key.pem');
    writeFileSync(`${file}.sig`, signature);
    console.log(`Signed ${file}`);
  }
}
