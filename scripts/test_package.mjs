import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, readdirSync, readFileSync, copyFileSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { digest, inspectNative, packagePayload, payloadFiles, releasePlan, startRegistry, verifyRelease } from './release_artifacts.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));
const args = process.argv.slice(2);
function option(name) {
  const index = args.indexOf(name);
  if (index < 0) return undefined;
  assert.ok(args[index + 1] && !args[index + 1].startsWith('--'), `${name} requires a value`);
  return args[index + 1];
}
// A stray override would make the loader skip the bundled addon.
function environment() {
  const env = { ...process.env, npm_config_audit: 'false', npm_config_fund: 'false' };
  delete env.NAPI_RS_NATIVE_LIBRARY_PATH;
  return env;
}
function run(command, argv, cwd) {
  const result = spawnSync(command, argv, { cwd, encoding: 'utf8', env: environment() });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, `${basename(command)} failed: ${(result.stderr || result.stdout).slice(-6000)}`);
  return result.stdout;
}
function npm(argv, cwd) {
  assert.ok(process.env.npm_execpath, 'run this check through npm run test:package');
  return run(process.execPath, [process.env.npm_execpath, ...argv], cwd);
}
// The registry lives in this process, so installs against it must not block the event loop.
function npmAsync(argv, cwd) {
  assert.ok(process.env.npm_execpath, 'run this check through npm run test:package');
  return new Promise((done, fail) => {
    const child = spawn(process.execPath, [process.env.npm_execpath, ...argv], { cwd, env: environment() });
    let output = '';
    child.stdout.on('data', chunk => { output += chunk; });
    child.stderr.on('data', chunk => { output += chunk; });
    child.on('error', fail);
    child.on('close', status => status === 0 ? done(output) : fail(new Error(`npm ${argv[0]} failed: ${output.slice(-6000)}`)));
  });
}
function glibc() {
  if (process.platform !== 'linux') return undefined;
  process.report.excludeNetwork = true;
  return process.report.getReport().header.glibcVersionRuntime ? 'glibc' : 'musl';
}
function hostTarget() {
  const target = ({ darwin: { arm64: 'aarch64-apple-darwin', x64: 'x86_64-apple-darwin' }, linux: { x64: 'x86_64-unknown-linux-gnu' }, win32: { x64: 'x86_64-pc-windows-msvc' } })[process.platform]?.[process.arch];
  assert.ok(target, `${process.platform}/${process.arch} is not a declared release target`);
  assert.ok(glibc() !== 'musl', 'Linux releases target glibc only');
  return target;
}
function smokeSource(binary) {
  return `
    const assert = require('node:assert/strict');
    const fs = require('node:fs');
    const path = require('node:path');
    assert.equal(process.env.NAPI_RS_NATIVE_LIBRARY_PATH, undefined);
    const api = require('narrative-lens');
    const installed = path.dirname(require.resolve('narrative-lens'));
    const bundled = path.join(installed, ${JSON.stringify(binary)});
    assert.ok(require.cache[bundled], 'the loader must use the bundled addon for this host');
    const loadedAddons = Object.keys(require.cache).filter(file => file.endsWith('.node'));
    assert.deepEqual(loadedAddons, [bundled]);
    assert.deepEqual(fs.readdirSync(path.dirname(installed)).filter(name => name.startsWith('narrative-lens-')), []);
    for (const file of ['LICENSE', 'THIRD_PARTY_NOTICES']) assert.ok(fs.statSync(path.join(installed, file)).size);
    const text = '😀 She saw saw the bird.';
    const report = api.analyzeManuscript({ documentId: 'package', scenes: [{ id: 'first', text }], configuration: { rules: ['NL-GRAMMAR-REPETITION'] } });
    assert.equal(report.findings.length, 1);
    for (const evidence of report.findings[0].evidence) assert.equal(text.slice(evidence.range.utf16Start, evidence.range.utf16End), evidence.quote);
    assert.ok('characterAt' in api.trackWorldState(['Alice was in the cellar.'], ['Alice']).snapshots[0].facts[0]);
    assert.deepEqual(api.trackWorldStateCurrent(['Alice was in the cellar.'],['Alice']).facts, api.trackWorldState(['Alice was in the cellar.'],['Alice']).snapshots[0].facts);
    const source = {sceneId:'first',utf16Start:0,utf16End:3,quote:'The'};
    const authored = api.analyzeAuthorKnowledge({documentId:'authored',scenes:[{id:'first',text:'The key is hidden.'}]},[{id:'key',description:'The key is hidden',truth:'unknown',evidence:source}],[{id:'reader',sequence:1,propositionId:'key',action:{kind:'uncertain',actor:{kind:'reader'}},evidence:source}]);
    assert.equal(authored.states[0].classification,'uncertain');
    import('narrative-lens').then(async esm => assert.deepEqual(await esm.analyzeManuscriptAsync({ documentId: 'package', scenes: [{ id: 'first', text }], configuration: { rules: ['NL-GRAMMAR-REPETITION'] } }), report)).catch(error => { console.error(error); process.exitCode = 1; });
  `;
}
// A real ESM consumer: static named imports through the `import` export condition.
const esmSource = `
  import assert from 'node:assert/strict';
  import { createRequire } from 'node:module';
    import * as esm from 'narrative-lens';
  import { analyzeManuscript, analyzeManuscriptAsync } from 'narrative-lens';
  const cjs = createRequire(import.meta.url)('narrative-lens');
  assert.deepEqual(Object.keys(cjs).filter(name => !name.startsWith('__') && !(name in esm)), [], 'the ESM entry must export everything the CommonJS entry does');
  const input = { documentId: 'esm', scenes: [{ id: 'first', text: 'She saw saw the bird.' }], configuration: { rules: ['NL-GRAMMAR-REPETITION'] } };
  assert.equal(analyzeManuscript(input).findings.length, 1);
  assert.deepEqual(await analyzeManuscriptAsync(input), analyzeManuscript(input));
  const session = new esm.ManuscriptSession();
  const novel = { documentId: 'continuity', knownCharacters: ['Alice'],
    scenes: [{ id: 'death', text: 'Alice died.' }, { id: 'journey', text: 'Alice went to London.' }],
    configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } };
  const revision = await session.submit(novel);
  const local = { visibleOnly: true, visibleScenes: ['death', 'journey'], maxMillis: 30000 };
  assert.equal((await session.step(revision, local)).pendingScenes, 0);
  assert.equal((await session.step(revision, local)).workUnits, 0);
  assert.deepEqual(await session.currentReport(), [revision, null]);
  const updates = await session.step(revision, { maxMillis: 30000 });
  assert.ok(updates.upserted.some(f => f.ruleId === 'NL-NARRATIVE-DEPENDENCY' &&
    f.evidence.some(e => e.role === 'conflict' && e.quote === 'Alice died')));
  assert.deepEqual(await session.currentReport(), [revision, analyzeManuscript(novel)]);
  const changed = await session.update(revision, { kind: 'text', sceneId: 'death', start: 0, end: 11,
    replacement: 'Alice rested.' });
  assert.equal(changed.removed.length, 1);
  assert.deepEqual(await session.currentFindings(), [changed.revision, []]);
`;
function smoke(consumer, binary) {
  run(process.execPath, ['-e', smokeSource(binary)], consumer);
  writeFileSync(join(consumer, 'esm-consumer.mjs'), esmSource);
  run(process.execPath, ['esm-consumer.mjs'], consumer);
}
function consumerProject(parent, name) {
  const consumer = join(parent, name);
  mkdirSync(consumer);
  writeFileSync(join(consumer, 'package.json'), '{"private":true}');
  return consumer;
}
function typeCheck(consumer) {
  writeFileSync(join(consumer, 'consumer.mts'), "import { analyzeManuscript, trackWorldState } from 'narrative-lens';\nconst count: number = analyzeManuscript({documentId:'typed',scenes:[]}).summary.totalFindings;\nconst fact = trackWorldState(['Alice was in the cellar.'],['Alice']).snapshots[0].facts[0];\nif ('characterAt' in fact) { const location: string = fact.characterAt.location; void location; }\nvoid count;\n");
  writeFileSync(join(consumer, 'consumer.cts'), "import api = require('narrative-lens');\nconst count: number = api.analyzeManuscript({documentId:'typed',scenes:[]}).summary.totalFindings;\nvoid count;\n");
  writeFileSync(join(consumer, 'tsconfig.json'), JSON.stringify({ compilerOptions: { strict: true, noEmit: true, target: 'es2022', module: 'nodenext', moduleResolution: 'nodenext', types: [] }, files: ['consumer.mts', 'consumer.cts'] }));
  run(process.execPath, [join(root, 'node_modules', 'typescript', 'bin', 'tsc'), '-p', consumer], consumer);
}
const temporary = mkdtempSync(join(tmpdir(), 'narrative-lens-package-'));
try {
  const plan = releasePlan(root);
  const releaseOption = option('--release');
  const target = releaseOption ? hostTarget() : option('--target') || hostTarget();
  const entry = plan.targets.find(item => item.target === target);
  assert.ok(entry, `unknown package target: ${target}`);
  const { binary } = entry;
  const withTypes = args.includes('--types');
  let archive;
  let release;
  let directory;
  if (releaseOption) {
    const commit = option('--commit') ?? process.env.GITHUB_SHA;
    directory = resolve(releaseOption);
    release = verifyRelease(root, directory, { commit });
    archive = join(directory, release.root.filename);
  } else {
    inspectNative(readFileSync(join(root, binary)), target);
    const staging = consumerProject(temporary, 'package');
    for (const file of [...payloadFiles(plan.pkg), 'package.json', binary]) {
      const destination = join(staging, file);
      mkdirSync(dirname(destination), { recursive: true });
      copyFileSync(join(root, file), destination);
    }
    const output = resolve(option('--output') || join(root, 'target', 'package-smoke', target));
    mkdirSync(output, { recursive: true });
    const [packed] = JSON.parse(npm(['pack', '--ignore-scripts', '--json', '--pack-destination', output], staging));
    archive = join(output, packed.filename);
    const manifest = { target, version: plan.pkg.version, commit: process.env.GITHUB_SHA ?? null, nativeSha256: digest(join(staging, binary)), payload: packagePayload(root) };
    writeFileSync(join(output, 'manifest.json'), JSON.stringify(manifest, null, 2) + '\n');
  }

  const consumer = consumerProject(temporary, 'consumer');
  npm(['install', '--ignore-scripts', '--offline', '--no-package-lock', archive], consumer);
  smoke(consumer, binary);

  const attestation = { schema: 1, kind: 'smoke', types: false, registryResolution: false, checks: ['cjs', 'esm', 'manuscript', 'notices', 'bundled-addon'] };
  if (release) {
    const registry = await startRegistry(directory, release);
    try {
      const registryConsumer = consumerProject(temporary, 'registry');
      await npmAsync(['install', `${release.name}@${release.version}`, '--registry', registry.url, '--cache', join(temporary, 'registry-cache'), '--ignore-scripts', '--no-package-lock'], registryConsumer);
      smoke(registryConsumer, binary);
      if (withTypes) typeCheck(registryConsumer);
      attestation.registryResolution = true;
    } finally {
      await registry.close();
    }
    const built = release.platforms.find(item => item.target === target);
    Object.assign(attestation, {
      commit: release.commit,
      version: release.version,
      target,
      platform: process.platform,
      arch: process.arch,
      libc: glibc(),
      node: process.versions.node,
      npm: npm(['--version'], temporary).trim(),
      releaseManifestSha256: digest(join(directory, 'release-manifest.json')),
      nativeSha256: built.nativeSha256,
      archive: { filename: release.root.filename, sha256: release.root.sha256 },
      types: withTypes,
    });
    if (attestation.libc === undefined) delete attestation.libc;
    const attest = option('--attest');
    if (attest) {
      mkdirSync(dirname(resolve(attest)), { recursive: true });
      writeFileSync(resolve(attest), JSON.stringify(attestation, null, 2) + '\n');
    }
  } else {
    typeCheck(consumer);
  }
  process.stdout.write(`Installed package CJS, ESM and manuscript smoke passed on ${process.platform}/${process.arch} Node ${process.version}${release ? ' with registry resolution' : ''}\n`);
} finally {
  rmSync(temporary, { recursive: true, force: true });
}
