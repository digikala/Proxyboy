// Builds the release app and exports it to ./release:
//   release/<Product>.app                      ready to run or drag to /Applications
//   release/<Product>-<version>-<arch>.zip     the same app, zipped for sharing
//
// Run with `pnpm build:app`.

import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, rmSync, statSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const config = JSON.parse(readFileSync(join(root, 'src-tauri', 'tauri.conf.json'), 'utf8'));
const { productName, version } = config;

/** Runs a command with its output shown, and stops the script if it fails. */
function run(command, args) {
  const result = spawnSync(command, args, { cwd: root, stdio: 'inherit' });
  if (result.error) {
    console.error(`\nCould not run ${command}: ${result.error.message}`);
    process.exit(1);
  }
  if (result.status !== 0) process.exit(result.status ?? 1);
}

if (process.platform !== 'darwin') {
  console.error('build:app produces a macOS app bundle and has to run on macOS.');
  process.exit(1);
}

// `tauri` is on PATH because pnpm runs this script with node_modules/.bin prepended.
// It runs the frontend build (beforeBuildCommand) and the Rust release build itself.
run('tauri', ['build', '--bundles', 'app']);

const built = join(root, 'target', 'release', 'bundle', 'macos', `${productName}.app`);
if (!existsSync(built)) {
  console.error(`\nThe build finished but ${relative(root, built)} is missing.`);
  process.exit(1);
}

const outDir = join(root, 'release');
const app = join(outDir, `${productName}.app`);
const zip = join(outDir, `${productName}-${version}-${process.arch}.zip`);

// Start from an empty folder so an older version's zip is not left next to the new one.
rmSync(outDir, { recursive: true, force: true });
mkdirSync(outDir, { recursive: true });

// ditto, not cp or zip: it keeps the symlinks, permissions and extended attributes an
// app bundle depends on, and its archives unpack correctly in Finder.
run('ditto', [built, app]);
run('ditto', ['-c', '-k', '--sequesterRsrc', '--keepParent', app, zip]);

const megabytes = (path) => `${(statSync(path).size / 1024 / 1024).toFixed(1)} MB`;
console.log(`\n${productName} ${version} exported:`);
console.log(`  ${relative(root, app)}`);
console.log(`  ${relative(root, zip)}  (${megabytes(zip)})`);
