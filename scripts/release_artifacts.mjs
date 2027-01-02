import { createHash } from 'node:crypto';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { homedir } from 'node:os';
import { createRequire } from 'node:module';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { isDeepStrictEqual } from 'node:util';
import { gunzipSync } from 'node:zlib';

// Node lines the package promises to run on (engines.node >=18, active LTS, current).
export const supportedNodeMajors = [18, 20, 22, 24, 26];

// Node 18-24 are Tier 1 on glibc >= 2.28 (nodejs/node BUILDING.md), so the Linux addon must not need more.
export const glibcFloor = '2.28';
const newerVersion = (a, b) => {
  const x = a.split('.').map(Number);
  const y = b.split('.').map(Number);
  for (let index = 0; index < 3; index += 1) if ((x[index] ?? 0) !== (y[index] ?? 0)) return (x[index] ?? 0) > (y[index] ?? 0);
  return false;
};

export const platforms = {
  'x86_64-apple-darwin': { suffix: 'darwin-x64', os: 'darwin', cpu: 'x64', format: 'macho', machine: 0x01000007 },
  'aarch64-apple-darwin': { suffix: 'darwin-arm64', os: 'darwin', cpu: 'arm64', format: 'macho', machine: 0x0100000c },
  'x86_64-unknown-linux-gnu': { suffix: 'linux-x64-gnu', os: 'linux', cpu: 'x64', libc: 'glibc', format: 'elf', machine: 0x3e },
  'x86_64-pc-windows-msvc': { suffix: 'win32-x64-msvc', os: 'win32', cpu: 'x64', format: 'pe', machine: 0x8664 },
};

const manifestName = 'release-manifest.json';
const maxTarballBytes = 512 * 1024 * 1024;

export function platform(target) {
  const value = platforms[target];
  if (!value) throw new Error(`unsupported release target: ${target}`);
  return value;
}

export function digest(path) {
  return createHash('sha256').update(readFileSync(path)).digest('hex');
}

const sha256 = buffer => createHash('sha256').update(buffer).digest('hex');
const readJson = path => JSON.parse(readFileSync(path, 'utf8'));
// Git's Windows checkout can change line endings without changing the payload.
const textDigest = buffer => sha256(Buffer.from(buffer.toString('utf8').replace(/\r\n/g, '\n')));
function ensure(condition, message) {
  if (!condition) throw new Error(message);
}

export function payloadFiles(pkg) {
  return [...pkg.files.filter(name => !name.endsWith('.node')), 'README.md', 'LICENSE'];
}

export function packagePayload(root) {
  const pkg = readJson(join(root, 'package.json'));
  return Object.fromEntries(payloadFiles(pkg).map(filename => [filename, textDigest(readFileSync(join(root, filename)))]));
}

function buildPaths(root, env) {
  const prefixes = new Map();
  for (const [directory, to] of [[homedir(), '/builder'], [env.CARGO_HOME || join(homedir(), '.cargo'), '/cargo'],
    [root, '/narrative-lens'], [env.CARGO_TARGET_DIR || env.CARGO_BUILD_TARGET_DIR || join(root, 'target'), '/build']]) {
    const from = resolve(root, directory);
    prefixes.set(from, to);
    if (existsSync(from)) prefixes.set(realpathSync.native(from), to);
  }
  return prefixes;
}

function buildRelease(root, args) {
  const payload = packagePayload(root);
  const manifest = createRequire(import.meta.url).resolve('@napi-rs/cli/package.json');
  const cli = resolve(dirname(manifest), readJson(manifest).bin.napi);
  const env = { ...process.env };
  const flags = env.CARGO_ENCODED_RUSTFLAGS?.split('\x1f') ?? (env.RUSTFLAGS || '').split(/\s+/);
  const prefixes = buildPaths(root, env);
  for (const [from, to] of [...prefixes].sort((a, b) => a[0].length - b[0].length)) {
    flags.push('--remap-path-prefix=' + from + '=' + to);
  }
  env.CARGO_ENCODED_RUSTFLAGS = flags.filter(Boolean).join('\x1f');
  const result = spawnSync(process.execPath, [cli, 'build', '--platform', '--no-js', '--release', '--features', 'node-api', ...args],
    { cwd: root, env, stdio: 'inherit' });
  if (result.error) throw result.error;
  if (result.status === 0) {
    ensure(isDeepStrictEqual(packagePayload(root), payload), 'Native build changed the package. Regenerate index.d.ts with npm run build:debug and commit the result.');
  }
  return result.status ?? 1;
}

/** Validates the native module container, CPU and N-API registration for a target. */
export function inspectNative(buffer, target) {
  const host = platform(target);
  const reject = reason => { throw new Error(`invalid native artifact for ${target}: ${reason}`); };
  let format;
  let machine;
  if (buffer.length >= 8 && buffer.readUInt32LE(0) === 0xfeedfacf) {
    format = 'macho';
    machine = buffer.readUInt32LE(4);
  } else if (buffer.length >= 20 && buffer.readUInt32BE(0) === 0x7f454c46) {
    format = 'elf';
    if (buffer[4] !== 2 || buffer[5] !== 1) reject('not a 64-bit little-endian ELF object');
    if (buffer.readUInt16LE(16) !== 3) reject('ELF object is not a shared library');
    machine = buffer.readUInt16LE(18);
  } else if (buffer.length >= 64 && buffer.readUInt16LE(0) === 0x5a4d) {
    const header = buffer.readUInt32LE(0x3c);
    if (header + 6 > buffer.length || buffer.readUInt32LE(header) !== 0x00004550) reject('truncated PE header');
    format = 'pe';
    machine = buffer.readUInt16LE(header + 4);
  } else {
    reject('unrecognized binary format');
  }
  if (format !== host.format || machine !== host.machine) reject(`${format} machine 0x${machine.toString(16)} does not match ${host.format} 0x${host.machine.toString(16)}`);
  if (!buffer.includes('napi_register_module_v1')) reject('missing N-API module registration');
  for (const directory of buildPaths(fileURLToPath(new URL('..', import.meta.url)), process.env).keys()) {
    const variants = [directory + '/', directory + '\\', directory.replaceAll('\\', '/') + '/'];
    if (variants.some(prefix => buffer.includes(Buffer.from(prefix)))) {
      reject('contains a local build path');
    }
  }
  if (format !== 'elf') return {};
  const versions = [...buffer.toString('latin1').matchAll(/GLIBC_(\d+)\.(\d+)(?:\.(\d+))?/g)].map(match => match.slice(1).map(part => Number(part ?? 0)));
  versions.sort((a, b) => a[0] - b[0] || a[1] - b[1] || (a[2] ?? 0) - (b[2] ?? 0));
  const highest = versions.at(-1);
  return highest ? { glibcMax: highest.slice(0, highest[2] ? 3 : 2).join('.') } : {};
}

function field(header, start, length) {
  const end = header.indexOf(0, start);
  return header.toString('utf8', start, end >= 0 && end < start + length ? end : start + length);
}

/** Reads an npm-style gzip ustar archive into a map of package-relative paths. */
export function readTarball(path) {
  const data = gunzipSync(readFileSync(path), { maxOutputLength: maxTarballBytes });
  const entries = new Map();
  let offset = 0;
  let override;
  while (offset + 512 <= data.length) {
    const header = data.subarray(offset, offset + 512);
    if (header.every(byte => byte === 0)) break;
    let sum = 0;
    for (let index = 0; index < 512; index += 1) sum += index >= 148 && index < 156 ? 32 : header[index];
    ensure(sum === Number.parseInt(field(header, 148, 8).trim(), 8), `corrupt tar header in ${basename(path)}`);
    const size = Number.parseInt(field(header, 124, 12).trim() || '0', 8);
    const type = String.fromCharCode(header[156] || 48);
    offset += 512;
    ensure(Number.isSafeInteger(size) && size >= 0 && offset + size <= data.length, `truncated tar entry in ${basename(path)}`);
    const body = data.subarray(offset, offset + size);
    offset += Math.ceil(size / 512) * 512;
    if (type === 'g') continue;
    if (type === 'x') {
      const record = /\d+ path=([^\n]*)\n/.exec(body.toString('utf8'));
      override = record?.[1];
      continue;
    }
    const prefix = field(header, 345, 155);
    const name = override ?? (prefix ? `${prefix}/${field(header, 0, 100)}` : field(header, 0, 100));
    override = undefined;
    if (type === '5') continue;
    ensure(type === '0', `unsupported tar entry type ${type} in ${basename(path)}: ${name}`);
    const segments = name.split('/');
    ensure(segments[0] === 'package' && segments.length >= 2 && segments.every(segment => segment && segment !== '.' && segment !== '..' && !segment.includes('\\')), `unsafe tar path in ${basename(path)}: ${name}`);
    const relative = segments.slice(1).join('/');
    ensure(!entries.has(relative), `duplicate tar entry in ${basename(path)}: ${relative}`);
    entries.set(relative, Buffer.from(body));
  }
  return entries;
}

function describePack(path) {
  const bytes = readFileSync(path);
  const files = readTarball(path);
  ensure(files.has('package.json'), `tarball has no package.json: ${basename(path)}`);
  return {
    files,
    metadata: JSON.parse(files.get('package.json').toString('utf8')),
    sha256: sha256(bytes),
    integrity: `sha512-${createHash('sha512').update(bytes).digest('base64')}`,
    shasum: createHash('sha1').update(bytes).digest('hex'),
  };
}

export function releasePlan(root) {
  const pkg = readJson(join(root, 'package.json'));
  ensure(/^[a-z0-9][a-z0-9._-]{0,127}$/.test(pkg.name), 'invalid package name');
  ensure(/^[A-Za-z0-9._-]{1,128}$/.test(pkg.napi.binaryName), 'invalid native binary name');
  const targets = pkg.napi.targets;
  ensure(Array.isArray(targets) && targets.length > 0 && new Set(targets).size === targets.length, 'release targets must be a nonempty unique list');
  return {
    pkg,
    rootFilename: `${pkg.name}-${pkg.version}.tgz`,
    targets: targets.map(target => {
      const host = platform(target);
      return { target, host, binary: `${pkg.napi.binaryName}.${host.suffix}.node` };
    }),
  };
}

/** Derives every release fact from the single tarball. */
export function describeRelease(root, directory, commit) {
  const plan = releasePlan(root);
  const pack = describePack(join(directory, plan.rootFilename));
  const payload = packagePayload(root);
  const expected = new Set(['package.json', ...Object.keys(payload), ...plan.targets.map(item => item.binary)]);
  for (const file of pack.files.keys()) ensure(expected.has(file), `unexpected file in ${plan.pkg.name}: ${file}`);
  for (const file of expected) ensure(pack.files.has(file), `${plan.pkg.name} is missing ${file}`);
  ensure(!pack.metadata.optionalDependencies && isDeepStrictEqual(pack.metadata, plan.pkg), 'packed metadata differs from the repository package.json or declares optional dependencies');
  for (const [file, sha] of Object.entries(payload)) {
    ensure(textDigest(pack.files.get(file)) === sha, `packed payload differs: ${file}`);
  }
  return {
    schema: 2,
    name: plan.pkg.name,
    version: plan.pkg.version,
    commit,
    root: { filename: plan.rootFilename, sha256: pack.sha256, integrity: pack.integrity },
    platforms: plan.targets.map(({ target, host, binary }) => {
      const bytes = pack.files.get(binary);
      ensure(bytes.length, `empty native artifact: ${target}`);
      const native = inspectNative(bytes, target);
      ensure(!host.libc || !newerVersion(native.glibcMax ?? '0', glibcFloor), `native module for ${target} needs glibc ${native.glibcMax}, newer than ${glibcFloor}`);
      return { target, nativeSha256: sha256(bytes), ...native };
    }),
    payload,
  };
}

export function packRelease(root, directory, commit) {
  ensure(/^[0-9a-f]{40}$/.test(commit ?? ''), 'a full 40-character commit SHA is required');
  mkdirSync(directory, { recursive: true });
  const [command, prefix] = process.env.npm_execpath ? [process.execPath, [process.env.npm_execpath]] : ['npm', []];
  const result = spawnSync(command, [...prefix, 'pack', '--ignore-scripts', '--json', '--pack-destination', directory], { cwd: root, encoding: 'utf8', shell: !process.env.npm_execpath && process.platform === 'win32' });
  ensure(!result.error && result.status === 0, `npm pack failed: ${(result.stderr || result.error?.message || '').slice(-4000)}`);
  const manifest = describeRelease(root, directory, commit);
  writeFileSync(join(directory, manifestName), JSON.stringify(manifest, null, 2) + '\n');
  return verifyRelease(root, directory, { commit });
}

export function verifyRelease(root, directory, { commit } = {}) {
  ensure(/^[0-9a-f]{40}$/.test(commit ?? ''), 'the expected commit SHA is required');
  const plan = releasePlan(root);
  const present = new Set(readdirSync(directory));
  for (const name of [manifestName, plan.rootFilename]) ensure(present.delete(name), `missing release file: ${name}`);
  ensure(present.size === 0, `unexpected release file: ${[...present][0]}`);
  const manifest = readJson(join(directory, manifestName));
  ensure(manifest.schema === 2, 'unsupported release manifest schema');
  ensure(manifest.name === plan.pkg.name && manifest.version === plan.pkg.version, `stale release: manifest is ${manifest.name}@${manifest.version}, expected ${plan.pkg.name}@${plan.pkg.version}`);
  ensure(manifest.commit === commit, `release was assembled from ${manifest.commit}, expected ${commit}`);
  ensure(digest(join(directory, plan.rootFilename)) === manifest.root?.sha256, 'root tarball digest changed after assembly');
  const actual = describeRelease(root, directory, commit);
  ensure(isDeepStrictEqual(actual, manifest), 'release manifest differs from packed contents');
  return actual;
}

export function verifyAttestations(root, directory, { commit, manifestSha256, manifest }) {
  const plan = releasePlan(root);
  const files = [];
  const visit = folder => {
    for (const entry of readdirSync(folder, { withFileTypes: true })) {
      const path = join(folder, entry.name);
      if (entry.isDirectory()) visit(path);
      else if (entry.name.endsWith('.json')) files.push(path);
    }
  };
  visit(directory);
  const seen = new Map();
  const typed = new Set();
  for (const file of files) {
    const item = readJson(file);
    const label = `${basename(file)}`;
    const entry = plan.targets.find(candidate => candidate.target === item.target);
    ensure(item.schema === 1 && item.kind === 'smoke' && entry, `invalid smoke attestation: ${label}`);
    ensure(item.commit === commit && item.version === plan.pkg.version, `stale smoke attestation: ${label}`);
    ensure(item.releaseManifestSha256 === manifestSha256, `smoke attestation is for a different release: ${label}`);
    ensure(item.platform === entry.host.os && item.arch === entry.host.cpu && (!entry.host.libc || item.libc === entry.host.libc), `smoke attestation ran on the wrong platform: ${label}`);
    const major = Number.parseInt(item.node, 10);
    ensure(supportedNodeMajors.includes(major) && /^\d+\.\d+\.\d+/.test(item.node), `smoke attestation has an unsupported Node version: ${label}`);
    const built = manifest.platforms.find(candidate => candidate.target === item.target);
    ensure(item.nativeSha256 === built.nativeSha256 && isDeepStrictEqual(item.archive, { filename: manifest.root.filename, sha256: manifest.root.sha256 }), `smoke attestation tested a different archive: ${label}`);
    ensure(item.registryResolution === true && Array.isArray(item.checks) && ['cjs', 'esm', 'manuscript', 'notices', 'bundled-addon'].every(name => item.checks.includes(name)), `smoke attestation is incomplete: ${label}`);
    const key = `${item.target}|${major}`;
    ensure(!seen.has(key), `duplicate smoke attestation: ${item.target} Node ${major}`);
    seen.set(key, item);
    if (item.types === true) typed.add(item.target);
  }
  for (const item of plan.targets) {
    for (const major of supportedNodeMajors) ensure(seen.has(`${item.target}|${major}`), `missing smoke attestation: ${item.target} Node ${major}`);
    ensure(typed.has(item.target), `missing TypeScript consumer attestation: ${item.target}`);
  }
  return seen.size;
}

export function publishRelease(root, directory, { commit, dryRun = false, provenance = false, registry } = {}) {
  const { name, version, root: archive } = verifyRelease(root, directory, { commit });
  const [command, prefix] = process.env.npm_execpath ? [process.execPath, [process.env.npm_execpath]] : ['npm', []];
  const npm = args => spawnSync(command, [...prefix, ...args, ...registry ? ['--registry', registry] : []], { encoding: 'utf8' });
  const tag = version.includes('-') ? ['--tag', 'next'] : [];
  const path = join(directory, archive.filename);
  const existing = npm(['view', `${name}@${version}`, 'dist.integrity']);
  if (existing.status === 0 && existing.stdout.trim()) {
    ensure(existing.stdout.trim() === archive.integrity, `${name}@${version} is already published with different content`);
    return { name, skipped: true };
  }
  ensure(digest(path) === archive.sha256, `tarball changed before publication: ${archive.filename}`);
  const result = npm(['publish', path, '--ignore-scripts', '--access', 'public', ...tag, ...provenance ? ['--provenance'] : [], ...dryRun ? ['--dry-run'] : []]);
  ensure(!result.error && result.status === 0, `npm publish failed for ${name}: ${(result.stderr || result.error?.message || '').slice(-4000)}`);
  return { name, skipped: false };
}

/** Serves the verified tarball for a registry-style smoke install. */
export function startRegistry(directory, manifest) {
  const filename = manifest.root.filename;
  const path = join(directory, filename);
  const pack = describePack(path);
  ensure(pack.sha256 === manifest.root.sha256, 'registry smoke tarball changed after verification');
  const server = createServer((request, response) => {
    const route = request.url;
    const base = `http://127.0.0.1:${server.address().port}`;
    if (route === `/-/${filename}`) {
      response.writeHead(200, { 'content-type': 'application/octet-stream' }).end(readFileSync(path));
      return;
    }
    if (route !== `/${manifest.name}`) {
      response.writeHead(404, { 'content-type': 'application/json' }).end('{"error":"not found"}');
      return;
    }
    const version = pack.metadata.version;
    response.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify({
      name: manifest.name,
      'dist-tags': { latest: version },
      versions: { [version]: { ...pack.metadata, _id: `${manifest.name}@${version}`, dist: { tarball: `${base}/-/${filename}`, shasum: pack.shasum, integrity: pack.integrity } } },
    }));
  });
  return new Promise((resolveStart, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => resolveStart({ url: `http://127.0.0.1:${server.address().port}`, close: () => new Promise(done => server.close(done)) }));
  });
}

function option(args, name) {
  const index = args.indexOf(name);
  if (index < 0) return undefined;
  ensure(args[index + 1] && !args[index + 1].startsWith('--'), `${name} requires a value`);
  return args[index + 1];
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const root = resolve(fileURLToPath(new URL('..', import.meta.url)));
  const args = process.argv.slice(2);
  try {
    const commit = option(args, '--commit') ?? process.env.GITHUB_SHA;
    if (args[0] === 'build') {
      process.exitCode = buildRelease(root, args.slice(1));
    } else if (args[0] === 'pack') {
      const manifest = packRelease(root, resolve(args[1] ?? 'release-packages'), commit);
      process.stdout.write(`Packed one release tarball for ${manifest.commit}\n`);
      for (const item of manifest.platforms) process.stdout.write(`  ${item.target} native ${item.nativeSha256.slice(0, 12)}${item.glibcMax ? ` needs glibc >= ${item.glibcMax}` : ''}\n`);
    } else if (args[0] === 'publish') {
      const item = publishRelease(root, resolve(args[1] ?? 'release-packages'), { commit, dryRun: args.includes('--dry-run'), provenance: args.includes('--provenance'), registry: option(args, '--registry') });
      process.stdout.write(`${item.skipped ? 'Already published' : args.includes('--dry-run') ? 'Dry-run verified' : 'Published'} ${item.name}\n`);
    } else {
      throw new Error('expected pack or publish');
    }
  } catch (error) {
    process.stderr.write(`Release artifact validation failed: ${error.message}\n`);
    process.exitCode = 1;
  }
}
