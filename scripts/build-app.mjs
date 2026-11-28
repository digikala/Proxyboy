// Builds the release app and exports it to ./release.
//
// On macOS:
//   release/<Product>.app                      ready to run or drag to /Applications
//   release/<Product>-<version>-<arch>.zip     the same app, zipped for sharing
//
// On Windows:
//   release/<Product>-<version>-windows-<arch>-setup.exe   the installer
//   release/<Product>-<version>-windows-<arch>.zip         the installer, zipped for the update check
//
// Run with `pnpm build:app`. On Windows, `pnpm build:app --target aarch64-pc-windows-msvc`
// builds for ARM64 from an x64 machine (and `x86_64-pc-windows-msvc` the other way).

import { spawnSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync } from 'node:fs';
import { basename, dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const config = JSON.parse(readFileSync(join(root, 'src-tauri', 'tauri.conf.json'), 'utf8'));
const { productName, version } = config;

/** Runs a command with its output shown, and stops the script if it fails. */
function run(command, args, options = {}) {
  const result = spawnSync(command, args, { cwd: root, stdio: 'inherit', ...options });
  if (result.error) {
    console.error(`\nCould not run ${command}: ${result.error.message}`);
    process.exit(1);
  }
  if (result.status !== 0) process.exit(result.status ?? 1);
}

function fail(message) {
  console.error(`\n${message}`);
  process.exit(1);
}

/** The value of `--target <triple>` or `--target=<triple>` on the command line, if given. */
function targetTriple() {
  const args = process.argv.slice(2);
  const index = args.findIndex((arg) => arg === '--target' || arg.startsWith('--target='));
  if (index === -1) return null;
  const value = args[index].includes('=') ? args[index].split('=')[1] : args[index + 1];
  if (!value) fail('--target needs a Rust target, such as aarch64-pc-windows-msvc.');
  return value;
}

const megabytes = (path) => `${(statSync(path).size / 1024 / 1024).toFixed(1)} MB`;

const outDir = join(root, 'release');

/** Starts from an empty folder so an older version's files are not left next to the new ones. */
function emptyOutDir() {
  rmSync(outDir, { recursive: true, force: true });
  mkdirSync(outDir, { recursive: true });
}

function report(files) {
  console.log(`\n${productName} ${version} exported:`);
  for (const file of files) console.log(`  ${relative(root, file)}  (${megabytes(file)})`);
}

function buildMac() {
  if (targetTriple()) fail('--target is only supported on Windows; on macOS the app is built for this Mac.');

  // `tauri` is on PATH because pnpm runs this script with node_modules/.bin prepended.
  // It runs the frontend build (beforeBuildCommand) and the Rust release build itself.
  run('tauri', ['build', '--bundles', 'app']);

  const built = join(root, 'target', 'release', 'bundle', 'macos', `${productName}.app`);
  if (!existsSync(built)) fail(`The build finished but ${relative(root, built)} is missing.`);

  const app = join(outDir, `${productName}.app`);
  const zip = join(outDir, `${productName}-${version}-${process.arch}.zip`);
  emptyOutDir();

  // ditto, not cp or zip: it keeps the symlinks, permissions and extended attributes an
  // app bundle depends on, and its archives unpack correctly in Finder.
  run('ditto', [built, app]);
  run('ditto', ['-c', '-k', '--sequesterRsrc', '--keepParent', app, zip]);

  console.log(`\n${productName} ${version} exported:`);
  console.log(`  ${relative(root, app)}`);
  console.log(`  ${relative(root, zip)}  (${megabytes(zip)})`);
}

function buildWindows() {
  const triple = targetTriple();
  const archOfTriple = { aarch64: 'arm64', x86_64: 'x64', i686: 'ia32' };
  const arch = triple ? archOfTriple[triple.split('-')[0]] : process.arch;
  if (!arch) fail(`Do not know how releases name the architecture of ${triple}.`);

  // shell: on Windows `tauri` in node_modules/.bin is a .cmd file, which only a shell can start.
  const args = ['build', '--bundles', 'nsis', ...(triple ? ['--target', triple] : [])];
  run('tauri', args, { shell: true });

  // With --target, cargo puts the build under target/<triple>/.
  const bundleDir = join(root, 'target', ...(triple ? [triple] : []), 'release', 'bundle', 'nsis');
  const installers = existsSync(bundleDir) ? readdirSync(bundleDir).filter((name) => name.endsWith('-setup.exe') && name.includes(version)) : [];
  if (installers.length !== 1) {
    fail(`The build finished but ${relative(root, bundleDir)} holds ${installers.length} installers for ${version} instead of one.`);
  }

  const name = `${productName}-${version}-windows-${arch}`;
  const installer = join(outDir, `${name}-setup.exe`);
  const zip = join(outDir, `${name}.zip`);
  emptyOutDir();
  copyFileSync(join(bundleDir, installers[0]), installer);
  // The tar that ships with Windows 10 and later writes a zip when asked with -a.
  run('tar', ['-a', '-c', '-f', zip, '-C', outDir, basename(installer)]);

  report([installer, zip]);
}

if (process.platform === 'darwin') buildMac();
else if (process.platform === 'win32') buildWindows();
else fail('build:app builds the macOS app on macOS and the Windows installer on Windows.');
