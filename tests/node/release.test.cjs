const test = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const zlib = require('node:zlib');

const COMMIT = 'a'.repeat(40);
const TARGETS = {
  'x86_64-apple-darwin': { suffix: 'darwin-x64', os: 'darwin', cpu: 'x64' },
  'aarch64-apple-darwin': { suffix: 'darwin-arm64', os: 'darwin', cpu: 'arm64' },
  'x86_64-unknown-linux-gnu': { suffix: 'linux-x64-gnu', os: 'linux', cpu: 'x64', libc: 'glibc' },
  'x86_64-pc-windows-msvc': { suffix: 'win32-x64-msvc', os: 'win32', cpu: 'x64' },
};
const NODES = [18, 20, 22, 24, 26];
const sha = value => crypto.createHash('sha256').update(value).digest('hex');
const scripts = () => import('../../scripts/release_artifacts.mjs');

function native(target, marker = '', { registration = true } = {}) {
  const b = Buffer.alloc(4096);
  if (target.includes('apple')) {
    b.writeUInt32LE(0xfeedfacf, 0);
    b.writeUInt32LE(target.startsWith('x86') ? 0x01000007 : 0x0100000c, 4);
  } else if (target.includes('linux')) {
    b.writeUInt32BE(0x7f454c46, 0); b[4] = 2; b[5] = 1; b.writeUInt16LE(3, 16); b.writeUInt16LE(0x3e, 18);
    b.write('GLIBC_2.17\0GLIBC_2.28\0', 2048);
  } else {
    b.writeUInt16LE(0x5a4d, 0); b.writeUInt32LE(0x80, 0x3c); b.writeUInt32LE(0x4550, 0x80); b.writeUInt16LE(0x8664, 0x84);
  }
  if (registration) b.write('napi_register_module_v1', 1024);
  b.write(marker, 3000);
  return b;
}

function tar(files) {
  const blocks = [];
  for (const [name, content] of Object.entries(files)) {
    if (name.endsWith(':type')) continue;
    const body = Buffer.from(content);
    const header = Buffer.alloc(512);
    header.write(name.startsWith('/') || name.startsWith('..') ? name : `package/${name}`, 0, 100);
    header.write('0000644\0', 100); header.write('0000000\0', 108); header.write('0000000\0', 116);
    header.write(`${body.length.toString(8).padStart(11, '0')}\0`, 124); header.write('00000000000\0', 136);
    header.write('        ', 148); header[156] = (files[`${name}:type`] ?? '0').charCodeAt(0);
    header.write('ustar\0', 257); header.write('00', 263);
    header.write(`${[...header].reduce((sum, byte) => sum + byte, 0).toString(8).padStart(6, '0')}\0 `, 148);
    blocks.push(header, body, Buffer.alloc((512 - body.length % 512) % 512));
  }
  return zlib.gzipSync(Buffer.concat([...blocks, Buffer.alloc(1024)]));
}

/** A repository root and a matching assembled release, optionally for a different version. */
async function fixture({ version = '0.1.0', targets = Object.keys(TARGETS) } = {}) {
  const lib = await scripts();
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'narrative-lens-release-'));
  const release = path.join(root, 'release-packages');
  fs.mkdirSync(release);
  const binaries = target => `narrative-lens.${TARGETS[target].suffix}.node`;
  const pkg = { name: 'narrative-lens', version: '0.1.0', license: 'Apache-2.0', main: 'index.js', files: ['index.js', 'THIRD_PARTY_NOTICES', ...targets.map(binaries)], engines: { node: '>=18' }, napi: { binaryName: 'narrative-lens', targets } };
  const texts = { 'index.js': 'module.exports = {};\n', 'README.md': 'readme\n', LICENSE: 'Apache license text\n', THIRD_PARTY_NOTICES: 'Resource copyright and license\n' };
  fs.writeFileSync(path.join(root, 'package.json'), JSON.stringify(pkg));
  for (const [name, text] of Object.entries(texts)) fs.writeFileSync(path.join(root, name), text);
  const filename = `narrative-lens-${version}.tgz`;
  fs.writeFileSync(path.join(release, filename), tar({
    ...texts,
    'package.json': JSON.stringify({ ...pkg, version }),
    ...Object.fromEntries(targets.map(target => [binaries(target), native(target, 'original')])),
  }));
  const context = {
    lib, root, release, pkg, filename,
    // Re-describe the tarballs, as an attacker or a stale job would leave a self-consistent manifest.
    refresh(commit = COMMIT) {
      const manifest = lib.describeRelease(root, release, commit);
      fs.writeFileSync(path.join(release, 'release-manifest.json'), JSON.stringify(manifest, null, 2));
      return manifest;
    },
    rewrite(change) {
      const file = path.join(release, filename);
      const entries = Object.fromEntries([...lib.readTarball(file)].map(([name, body]) => [name, body]));
      change(entries);
      fs.writeFileSync(file, tar(entries));
    },
    cleanup: () => fs.rmSync(root, { recursive: true, force: true }),
  };
  if (version === '0.1.0') context.refresh();
  else fs.writeFileSync(path.join(release, 'release-manifest.json'), JSON.stringify({ schema: 2, name: 'narrative-lens', version, commit: COMMIT }));
  return context;
}

test('each supported host loads its bundled addon without resolving another package', () => {
  const { runInNewContext } = require('node:vm');
  const source = fs.readFileSync(path.join(__dirname, '..', '..', 'index.js'), 'utf8');
  function load(platform, arch, glibcVersionRuntime) {
    const requested = [];
    const module = { exports: {} };
    runInNewContext(source, {
      module,
      process: { platform, arch, env: {}, report: { getReport: () => ({ header: { glibcVersionRuntime } }) } },
      require: name => {
        requested.push(name);
        return {};
      },
    });
    assert.equal(module.exports.__napiBindingTarget, 'native');
    return requested;
  }

  for (const host of Object.values(TARGETS)) {
    assert.deepEqual(load(host.os, host.cpu, host.libc && '2.28'), [`./narrative-lens.${host.suffix}.node`]);
  }
  assert.throws(() => load('linux', 'x64'), /no native addon/);
  assert.throws(() => load('linux', 'arm64', '2.28'), /no native addon/);
  assert.throws(() => load('win32', 'arm64'), /no native addon/);
});

test('native modules must match the target container, CPU and N-API registration', async () => {
  const { inspectNative } = await scripts();
  for (const target of Object.keys(TARGETS)) inspectNative(native(target), target);
  assert.throws(() => inspectNative(native('x86_64-apple-darwin', path.join(os.homedir(), 'build', 'source.rs')), 'x86_64-apple-darwin'), /local build path/);
  assert.throws(() => inspectNative(native('x86_64-apple-darwin'), 'aarch64-apple-darwin'), /does not match/);
  assert.throws(() => inspectNative(native('x86_64-unknown-linux-gnu'), 'x86_64-apple-darwin'), /does not match/);
  assert.throws(() => inspectNative(native('x86_64-pc-windows-msvc'), 'x86_64-unknown-linux-gnu'), /does not match/);
  assert.throws(() => inspectNative(Buffer.from('tested binary'), 'aarch64-apple-darwin'), /unrecognized binary format/);
  assert.throws(() => inspectNative(native('aarch64-apple-darwin').subarray(0, 6), 'aarch64-apple-darwin'), /unrecognized binary format/);
  assert.throws(() => inspectNative(native('aarch64-apple-darwin', '', { registration: false }), 'aarch64-apple-darwin'), /N-API/);
  assert.equal(inspectNative(native('x86_64-unknown-linux-gnu'), 'x86_64-unknown-linux-gnu').glibcMax, '2.28');
});

test('native inspection checks both the configured Cargo directory and its physical path', async () => {
  const { inspectNative } = await scripts();
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'narrative-lens-cargo-'));
  const previous = process.env.CARGO_HOME;
  try {
    const physical = fs.realpathSync.native(root);
    const alias = path.join(root, 'cache');
    fs.mkdirSync(path.join(root, 'registry'));
    fs.symlinkSync(path.join(root, 'registry'), alias, 'junction');
    process.env.CARGO_HOME = alias;
    for (const directory of [alias, path.join(physical, 'registry')]) {
      const buffer = native('x86_64-apple-darwin', path.join(directory, 'src', 'lib.rs'));
      assert.throws(() => inspectNative(buffer, 'x86_64-apple-darwin'), /local build path/);
    }
  } finally {
    if (previous === undefined) delete process.env.CARGO_HOME;
    else process.env.CARGO_HOME = previous;
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test('tar reader rejects traversal, links and corrupt archives', async () => {
  const { readTarball } = await scripts();
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'narrative-lens-tar-'));
  try {
    const read = files => { const file = path.join(root, 'x.tgz'); fs.writeFileSync(file, tar(files)); return readTarball(file); };
    assert.equal(read({ 'a/b.txt': 'ok' }).get('a/b.txt').toString(), 'ok');
    assert.throws(() => read({ '../escape': 'x' }), /unsafe tar path/);
    assert.throws(() => read({ '/abs': 'x' }), /unsafe tar path/);
    assert.throws(() => read({ 'a/../../b': 'x' }), /unsafe tar path/);
    assert.throws(() => read({ link: '', 'link:type': '2' }), /unsupported tar entry/);
    assert.throws(() => read({ a: '1', 'b/../a': '2' }), /unsafe tar path/);
    const damaged = zlib.gunzipSync(tar({ a: 'content' }));
    damaged[0] ^= 1;
    fs.writeFileSync(path.join(root, 'bad.tgz'), zlib.gzipSync(damaged));
    assert.throws(() => readTarball(path.join(root, 'bad.tgz')), /corrupt tar header/);
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});

test('assembled release is accepted only when complete, current and untampered', async () => {
  const f = await fixture();
  try {
    const { verifyRelease } = f.lib;
    assert.equal(verifyRelease(f.root, f.release, { commit: COMMIT }).platforms.length, 4);
    assert.throws(() => verifyRelease(f.root, f.release, { commit: 'b'.repeat(40) }), /assembled from/);
    assert.throws(() => verifyRelease(f.root, f.release, {}), /expected commit/);

    const tarball = path.join(f.release, f.filename);
    const original = fs.readFileSync(tarball);
    const manifestFile = path.join(f.release, 'release-manifest.json');
    fs.appendFileSync(tarball, 'x');
    assert.throws(() => verifyRelease(f.root, f.release, { commit: COMMIT }), /root tarball digest changed/);
    fs.writeFileSync(tarball, original);

    const manifest = JSON.parse(fs.readFileSync(manifestFile, 'utf8'));
    f.rewrite(files => { files['narrative-lens.darwin-arm64.node'] = native('aarch64-apple-darwin', 'swapped'); });
    manifest.root.sha256 = sha(fs.readFileSync(tarball));
    fs.writeFileSync(manifestFile, JSON.stringify(manifest));
    assert.throws(() => verifyRelease(f.root, f.release, { commit: COMMIT }), /manifest differs/);

    const cases = [
      ['missing native module', files => { delete files['narrative-lens.darwin-arm64.node']; }, /missing.*darwin-arm64/],
      ['empty native module', files => { files['narrative-lens.darwin-arm64.node'] = ''; }, /empty native artifact/],
      ['wrong CPU', files => { files['narrative-lens.darwin-arm64.node'] = native('x86_64-apple-darwin'); }, /does not match/],
      ['missing license', files => { delete files.LICENSE; }, /missing LICENSE/],
      ['changed notices', files => { files.THIRD_PARTY_NOTICES = 'old'; }, /payload differs.*NOTICES/],
      ['stray file', files => { files['.env'] = 'unexpected'; }, /unexpected file/],
      ['newer glibc requirement', files => { files['narrative-lens.linux-x64-gnu.node'] = Buffer.from(native('x86_64-unknown-linux-gnu').toString('latin1').replace('GLIBC_2.28', 'GLIBC_2.34'), 'latin1'); }, /needs glibc 2\.34/],
      ['platform dependency', files => { files['package.json'] = JSON.stringify({ ...f.pkg, optionalDependencies: { 'narrative-lens-darwin-arm64': f.pkg.version } }); }, /optional dependencies/],
      ['changed metadata', files => { files['package.json'] = JSON.stringify({ ...f.pkg, main: 'other.js' }); }, /metadata differs/],
      ['changed code', files => { files['index.js'] = 'module.exports = { changed: true };\n'; }, /payload differs/],
    ];
    for (const [label, change, expected] of cases) {
      fs.writeFileSync(tarball, original);
      f.rewrite(change);
      manifest.root.sha256 = sha(fs.readFileSync(tarball));
      fs.writeFileSync(manifestFile, JSON.stringify(manifest));
      assert.throws(() => verifyRelease(f.root, f.release, { commit: COMMIT }), expected, label);
    }
    fs.writeFileSync(tarball, original);
    f.refresh();

    const extra = path.join(f.release, 'narrative-lens-win32-x64-msvc-0.1.0.tgz');
    fs.writeFileSync(extra, 'old');
    assert.throws(() => verifyRelease(f.root, f.release, { commit: COMMIT }), /unexpected release file/);
    fs.rmSync(extra);
    fs.rmSync(tarball);
    assert.throws(() => verifyRelease(f.root, f.release, { commit: COMMIT }), /missing release file: narrative-lens-0.1.0.tgz/);
  } finally { f.cleanup(); }
});

test('release assembled for another version or target set is rejected', async () => {
  const stale = await fixture({ version: '0.0.9' });
  try {
    fs.renameSync(path.join(stale.release, stale.filename), path.join(stale.release, 'narrative-lens-0.1.0.tgz'));
    assert.throws(() => stale.lib.verifyRelease(stale.root, stale.release, { commit: COMMIT }), /stale release/);
  } finally { stale.cleanup(); }
  const partial = await fixture({ targets: ['aarch64-apple-darwin'] });
  try {
    fs.writeFileSync(path.join(partial.root, 'package.json'), JSON.stringify({ ...partial.pkg, napi: { binaryName: 'narrative-lens', targets: Object.keys(TARGETS) } }));
    assert.throws(() => partial.lib.verifyRelease(partial.root, partial.release, { commit: COMMIT }), /missing.*darwin-x64/);
  } finally { partial.cleanup(); }
});

test('payload hashes ignore checkout line endings but not content', async () => {
  const f = await fixture();
  try {
    fs.writeFileSync(path.join(f.root, 'index.js'), 'module.exports = {};\r\n');
    assert.equal(f.lib.verifyRelease(f.root, f.release, { commit: COMMIT }).platforms.length, 4);
    fs.writeFileSync(path.join(f.root, 'index.js'), 'module.exports = { changed: true };\n');
    assert.throws(() => f.lib.verifyRelease(f.root, f.release, { commit: COMMIT }), /payload differs/);
  } finally { f.cleanup(); }
});

function attestation(f, manifest, target, node, overrides = {}) {
  const host = TARGETS[target];
  const built = manifest.platforms.find(item => item.target === target);
  return {
    schema: 1, kind: 'smoke', commit: COMMIT, version: '0.1.0', target, platform: host.os, arch: host.cpu, ...host.libc && { libc: host.libc },
    node: `${node}.1.0`, npm: '10.0.0', types: node === 24, registryResolution: true, checks: ['cjs', 'esm', 'manuscript', 'notices', 'bundled-addon'],
    releaseManifestSha256: sha(fs.readFileSync(path.join(f.release, 'release-manifest.json'))), nativeSha256: built.nativeSha256,
    archive: { filename: manifest.root.filename, sha256: manifest.root.sha256 }, ...overrides,
  };
}

function attestations(f, manifest, change = () => {}) {
  const directory = fs.mkdtempSync(path.join(f.root, 'attestations-'));
  for (const target of Object.keys(TARGETS)) {
    for (const node of NODES) {
      const folder = path.join(directory, `attestation-${target}-node${node}`);
      fs.mkdirSync(folder);
      const item = attestation(f, manifest, target, node);
      change(item, target, node);
      fs.writeFileSync(path.join(folder, 'attestation.json'), JSON.stringify(item));
    }
  }
  return directory;
}

test('smoke attestations must cover every target and supported Node line for this release', async () => {
  const f = await fixture();
  try {
    const manifest = f.lib.verifyRelease(f.root, f.release, { commit: COMMIT });
    const options = { commit: COMMIT, manifest, manifestSha256: sha(fs.readFileSync(path.join(f.release, 'release-manifest.json'))) };
    assert.deepEqual(f.lib.supportedNodeMajors, NODES);
    assert.equal(f.lib.verifyAttestations(f.root, attestations(f, manifest), options), 20);
    const reject = (change, pattern) => assert.throws(() => f.lib.verifyAttestations(f.root, attestations(f, manifest, change), options), pattern);
    reject((item, target, node) => { if (target === 'x86_64-pc-windows-msvc' && node === 18) item.target = 'aarch64-apple-darwin'; }, /wrong platform|duplicate|missing/);
    reject((item, target, node) => { if (node === 22) item.node = '23.0.0'; }, /unsupported Node|missing smoke attestation/);
    reject((item, target, node) => { if (target === 'x86_64-apple-darwin') item.types = false; }, /TypeScript consumer/);
    reject(item => { item.commit = 'b'.repeat(40); }, /stale smoke attestation/);
    reject((item, target) => { if (target === 'aarch64-apple-darwin') item.releaseManifestSha256 = '0'.repeat(64); }, /different release/);
    reject((item, target, node) => { if (target === 'x86_64-unknown-linux-gnu' && node === 20) item.libc = 'musl'; }, /wrong platform/);
    reject((item, target, node) => { if (target === 'x86_64-unknown-linux-gnu' && node === 20) item.platform = 'darwin'; }, /wrong platform/);
    reject((item, target, node) => { if (node === 26) item.archive.sha256 = '1'.repeat(64); }, /different archive/);
    reject((item, target, node) => { if (node === 26) item.nativeSha256 = '1'.repeat(64); }, /different archive/);
    reject((item, target, node) => { if (node === 26) item.registryResolution = false; }, /incomplete/);
    reject((item, target, node) => { if (node === 26) item.checks = ['cjs']; }, /incomplete/);
    const directory = attestations(f, manifest);
    fs.rmSync(path.join(directory, 'attestation-x86_64-apple-darwin-node20'), { recursive: true });
    assert.throws(() => f.lib.verifyAttestations(f.root, directory, options), /missing smoke attestation: x86_64-apple-darwin Node 20/);
    const duplicate = attestations(f, manifest);
    fs.mkdirSync(path.join(duplicate, 'again'));
    fs.copyFileSync(path.join(duplicate, 'attestation-x86_64-apple-darwin-node20', 'attestation.json'), path.join(duplicate, 'again', 'attestation.json'));
    assert.throws(() => f.lib.verifyAttestations(f.root, duplicate, options), /duplicate smoke attestation/);
  } finally { f.cleanup(); }
});

test('publication gate binds tarballs to build-host tests, smoke runs and the commit', async () => {
  const f = await fixture();
  try {
    const { verifyTestedArtifacts } = await import('../../scripts/verify_tested_artifacts.mjs');
    const manifest = f.lib.verifyRelease(f.root, f.release, { commit: COMMIT });
    const prechecks = fs.mkdtempSync(path.join(f.root, 'prechecks-'));
    const payload = f.lib.packagePayload(f.root);
    const write = (change = () => {}) => {
      for (const item of manifest.platforms) {
        fs.mkdirSync(path.join(prechecks, `precheck-${item.target}`), { recursive: true });
        const tested = { target: item.target, version: '0.1.0', commit: COMMIT, nativeSha256: item.nativeSha256, payload };
        change(tested);
        fs.writeFileSync(path.join(prechecks, `precheck-${item.target}`, 'manifest.json'), JSON.stringify(tested));
      }
    };
    write();
    const gate = () => verifyTestedArtifacts(f.root, { release: f.release, attestations: attestations(f, manifest), prechecks, commit: COMMIT });
    assert.deepEqual(gate(), { targets: 4, smoke: 20 });
    write(tested => { tested.nativeSha256 = '2'.repeat(64); });
    assert.throws(gate, /release binary differs/);
    write(tested => { tested.commit = 'c'.repeat(40); });
    assert.throws(gate, /different commit/);
    write(tested => { tested.commit = null; });
    assert.throws(gate, /different commit/);
    write(tested => { tested.version = '0.0.9'; });
    assert.throws(gate, /tested version changed/);
    write();
    fs.writeFileSync(path.join(f.root, 'README.md'), 'readme\r\n');
    assert.deepEqual(gate(), { targets: 4, smoke: 20 });
    fs.writeFileSync(path.join(f.root, 'README.md'), 'changed readme\n');
    assert.throws(gate, /payload differs/);
  } finally { f.cleanup(); }
});

test('publication uploads one verified tarball and is idempotent', async () => {
  const f = await fixture();
  const log = path.join(f.root, 'npm.log');
  const fake = path.join(f.root, 'fake-npm.cjs');
  fs.writeFileSync(fake, `
    const fs = require('node:fs');
    const argv = process.argv.slice(2);
    fs.appendFileSync(${JSON.stringify(log)}, JSON.stringify(argv) + '\\n');
    const published = JSON.parse(fs.existsSync(${JSON.stringify(log + '.published')}) ? fs.readFileSync(${JSON.stringify(log + '.published')}, 'utf8') : '{}');
    if (argv[0] === 'view') { const integrity = published[argv[1].replace(/@0\\.1\\.0$/, '')]; if (integrity) process.stdout.write(integrity + '\\n'); process.exit(integrity ? 0 : 1); }
  `);
  const previous = process.env.npm_execpath;
  process.env.npm_execpath = fake;
  try {
    const manifest = f.lib.verifyRelease(f.root, f.release, { commit: COMMIT });
    const calls = () => fs.readFileSync(log, 'utf8').trim().split('\n').map(line => JSON.parse(line));
    const publishes = () => calls().filter(call => call[0] === 'publish');
    const published = f.lib.publishRelease(f.root, f.release, { commit: COMMIT, provenance: true });
    assert.deepEqual(published, { name: 'narrative-lens', skipped: false });
    assert.equal(publishes().length, 1);
    const [call] = publishes();
    assert.equal(call[1], path.join(f.release, manifest.root.filename));
    assert.ok(call.includes('--ignore-scripts') && call.includes('--provenance') && !call.includes('--dry-run'));

    fs.writeFileSync(log + '.published', JSON.stringify({ 'narrative-lens': manifest.root.integrity }));
    fs.rmSync(log);
    assert.equal(f.lib.publishRelease(f.root, f.release, { commit: COMMIT, dryRun: true }).skipped, true);
    assert.equal(publishes().length, 0);
    fs.writeFileSync(log + '.published', JSON.stringify({ 'narrative-lens': 'sha512-different' }));
    assert.throws(() => f.lib.publishRelease(f.root, f.release, { commit: COMMIT, dryRun: true }), /already published with different content/);

    // Nothing is uploaded when verification fails.
    fs.rmSync(log);
    fs.rmSync(log + '.published');
    fs.appendFileSync(path.join(f.release, 'narrative-lens-0.1.0.tgz'), 'x');
    assert.throws(() => f.lib.publishRelease(f.root, f.release, { commit: COMMIT }));
    assert.equal(fs.existsSync(log), false);
  } finally {
    if (previous === undefined) delete process.env.npm_execpath; else process.env.npm_execpath = previous;
    f.cleanup();
  }
});

test('release workflow publishes only after tested assembly and every smoke run', async () => {
  const { load } = await import('js-yaml');
  const read = name => fs.readFileSync(path.join(__dirname, '..', '..', '.github', 'workflows', name), 'utf8');
  const release = load(read('release.yml'));
  const assurance = load(read('platform-assurance.yml'));
  const pkg = require('../../package.json');
  const { supportedNodeMajors } = await scripts();
  assert.deepEqual(Object.keys(release.on), ['workflow_dispatch']);
  assert.deepEqual(Object.keys(assurance.on).sort(), ['workflow_call', 'workflow_dispatch']);
  assert.deepEqual(release.permissions, { contents: 'read' });
  assert.deepEqual(assurance.permissions, { contents: 'read' });
  assert.deepEqual(Object.keys(release.jobs), ['validate', 'assurance', 'publish']);
  assert.deepEqual(Object.keys(assurance.jobs), ['build', 'assemble', 'smoke']);
  assert.equal(release.jobs.assurance.uses, './.github/workflows/platform-assurance.yml');
  assert.equal(release.jobs.assurance.needs, 'validate');
  assert.deepEqual([...release.jobs.publish.needs].sort(), ['assurance', 'validate']);
  const jobs = assurance.jobs;
  assert.equal(jobs.assemble.needs, 'build');
  assert.equal(jobs.smoke.needs, 'assemble');

  // GitHub's matrix semantics: dimensions form the product; an `include` entry is merged into every
  // combination it does not contradict, or becomes its own job when it fits none (or when there are no dimensions).
  const expand = ({ include = [], ...dimensions }) => {
    const names = Object.keys(dimensions);
    let combinations = names.length ? [{}] : [];
    for (const name of names) combinations = combinations.flatMap(base => dimensions[name].map(value => ({ ...base, [name]: value })));
    const result = combinations.map(item => ({ ...item }));
    for (const entry of include) {
      const fits = result.filter(item => names.every(name => !(name in entry) || entry[name] === item[name]));
      if (fits.length && names.length) for (const item of fits) Object.assign(item, entry);
      else result.push({ ...entry });
    }
    return result;
  };
  const byTarget = Object.fromEntries(Object.entries({ 'x86_64-apple-darwin': /^macos-.*intel/, 'aarch64-apple-darwin': /^macos-(latest|\d+)$/, 'x86_64-unknown-linux-gnu': /^ubuntu-/, 'x86_64-pc-windows-msvc': /^windows-/ }));
  const targets = [...pkg.napi.targets].sort();
  const build = expand(jobs.build.strategy.matrix);
  assert.deepEqual(build.map(item => item.target).sort(), targets);
  const smoke = expand(jobs.smoke.strategy.matrix);
  assert.equal(smoke.length, targets.length * supportedNodeMajors.length, 'every target must run on every supported Node line');
  assert.deepEqual(smoke.map(item => `${item.target}|${item.node}`).sort(), targets.flatMap(target => supportedNodeMajors.map(node => `${target}|${node}`)).sort());
  for (const item of [...build, ...smoke]) assert.match(item.host, byTarget[item.target], `${item.target} runs on the wrong runner: ${item.host}`);
  assert.deepEqual([...new Set(build.map(item => item.host))].length, targets.length, 'one runner per target');
  assert.equal(jobs.build.strategy['fail-fast'], false);
  assert.equal(jobs.smoke.strategy['fail-fast'], false);
  assert.match(release.jobs.publish.if, /refs\/heads\/main/);
  assert.equal(release.jobs.publish.environment, 'npm-release');

  const everyJob = [...Object.entries(release.jobs), ...Object.entries(jobs)];
  assert.deepEqual(everyJob.filter(([, job]) => job.permissions?.['id-token'] === 'write').map(([name]) => name), ['publish']);
  for (const name of ['release.yml', 'platform-assurance.yml', 'publish-crate.yml']) {
    const uses = [...read(name).matchAll(/uses:\s+(\S+)/g)].map(match => match[1]).filter(value => !value.startsWith('./'));
    for (const value of uses) assert.match(value, /@[0-9a-f]{40}$/, `${value} must be pinned to a commit`);
  }

  const steps = release.jobs.publish.steps;
  const index = pattern => steps.findIndex(step => pattern.test(step.run ?? ''));
  const gate = index(/verify_tested_artifacts\.mjs/);
  const publish = index(/release_artifacts\.mjs publish/);
  assert.ok(gate >= 0 && publish > gate, 'the publication gate must run before publishing');
  const text = JSON.stringify([release, assurance]);
  assert.ok(!/npm publish/.test(text), 'publication goes through the verified-tarball publisher');
  assert.doesNotMatch(text, /napi (prepublish|create-npm-dirs|artifacts)/);
  assert.match(steps[publish].run, /--provenance/);
  const smokeRun = jobs.smoke.steps.map(step => step.run ?? '').join('\n');
  assert.match(smokeRun, /args=\(--release release-packages --attest "\$ATTESTATION"\)/);
  assert.match(smokeRun, /\[ "\$NODE_MAJOR" = 24 \]; then args\+=\(--types\)/);
  assert.match(smokeRun, /npm run test:package -- "\$\{args\[@\]\}"/);
  const uploads = jobs.smoke.steps.filter(step => /upload-artifact/.test(step.uses ?? ''));
  assert.match(uploads[0].with.name, /^attestation-/);

  const crate = load(read('publish-crate.yml'));
  assert.equal(crate.jobs.assurance.uses, './.github/workflows/platform-assurance.yml');
  assert.deepEqual(crate.jobs.publish.needs, ['validate', 'assurance']);
  const crateSteps = crate.jobs.publish.steps;
  assert.equal(crateSteps.find(step => /actions\/checkout/.test(step.uses)).with['persist-credentials'], false);
  const tagCheck = crateSteps.findIndex(step => /GITHUB_REF_NAME|release\.tag_name/.test(JSON.stringify(step)) && /Cargo\.toml|cargo metadata/.test(step.run ?? ''));
  const cargoPublish = crateSteps.findIndex(step => /cargo publish --locked$/.test(step.run ?? ''));
  assert.ok(tagCheck >= 0 && cargoPublish > tagCheck, 'the release tag must be checked against Cargo.toml before cargo publish');
});
