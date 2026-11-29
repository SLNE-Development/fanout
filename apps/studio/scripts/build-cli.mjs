#!/usr/bin/env node
// Builds the `fanout` CLI (crates/cli) in release mode and copies it to
// apps/studio/src-tauri/binaries/fanout-cli-<target-triple>[.exe], where Tauri picks it up as sidecar
// (`bundle.externalBin`). Usage: node apps/studio/scripts/build-cli.mjs [target-triple]
// Without a target the host triple is used (same as `tauri build` without --target).
// The sidecar is called `fanout-cli`, not `fanout`: tauri-build copies sidecars into target/<profile>/, where
// cargo's own `fanout` binary lives, and would overwrite it.
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, statSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '../../..');
const explicit = process.argv[2] || process.env.TAURI_ENV_TARGET_TRIPLE || '';
const host = /^host: (.+)$/m.exec(execFileSync('rustc', ['-vV'], { encoding: 'utf8' }))?.[1]?.trim();
const target = explicit || host;
if (!target) throw new Error('Target triple unknown (rustc -vV printed no host).');

const args = ['build', '--release', '--locked', '-p', 'fanout-cli', '--bin', 'fanout'];
if (explicit) args.push('--target', target);
execFileSync('cargo', args, { cwd: root, stdio: 'inherit' });

const ext = target.includes('windows') ? '.exe' : '';
const built = join(root, 'target', ...(explicit ? [target] : []), 'release', `fanout${ext}`);
const dest = join(root, 'apps/studio/src-tauri/binaries', `fanout-cli-${target}${ext}`);
mkdirSync(dirname(dest), { recursive: true });
copyFileSync(built, dest);
console.log(`fanout CLI -> ${dest} (${Math.round(statSync(dest).size / 1024)} KiB)`);
