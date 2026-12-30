import assert from 'node:assert/strict'
import { readFileSync, writeFileSync } from 'node:fs'
import { randomUUID } from 'node:crypto'
import { resolve } from 'node:path'
import { pathToFileURL } from 'node:url'
import { ManuscriptSession } from '../index.mjs'
import { drain, joined } from './document-reasoning/common.mjs'
import { digest, load as rawWorks } from './raw-continuity/corpus.mjs'

const verdicts = new Set(['useful', 'too_broad', 'incorrect', 'intentional', 'defer'])
const label = value => typeof value === 'string' && value.trim().length > 0 && value.length <= 256

export async function prepare({ works, developmentHashes, stage = 'revision', maxNotes = 12, gate, continuity = false }) {
  assert.ok(Array.isArray(works) && works.length && Array.isArray(developmentHashes))
  assert.ok(developmentHashes.every(h => /^[0-9a-f]{64}$/u.test(h)), 'expected SHA-256 development hashes')
  const used = new Set(developmentHashes)
  const documentIds = new Set()
  if (gate !== undefined) {
    for (const k of ['minWorks', 'minControls', 'minIssues']) assert.ok(Number.isSafeInteger(gate[k]) && gate[k] > 0)
    if (gate.maxControlRate !== undefined) assert.ok(Number.isFinite(gate.maxControlRate) && gate.maxControlRate >= 0 && gate.maxControlRate <= 1)
    for (const k of ['minUsefulRate', 'minRecall', 'maxHarmRate']) assert.ok(Number.isFinite(gate[k]) && gate[k] >= 0 && gate[k] <= 1)
  }
  const key = { stage, maxNotes, gate, works: [], notes: [] }
  const packet = { stage, reviewer: null, manuscripts: [], notes: [] }
  for (const { manuscript, issues } of works) {
    const { scenes, documentId } = manuscript
    assert.ok(Array.isArray(scenes) && scenes.length > 0 && scenes.every(s => typeof s.text === 'string'))
    const hash = digest(joined(scenes))
    assert.ok(!used.has(hash) && !documentIds.has(documentId), 'duplicate or development manuscript')
    used.add(hash)
    documentIds.add(documentId)
    assert.ok(Array.isArray(issues))
    const scenesById = new Map(scenes.map(scene => [scene.id, scene.text]))
    const issueIds = new Set()
    const citations = new Set()
    for (const issue of issues) {
      assert.ok(label(issue.id) && !issueIds.has(issue.id) && label(issue.ruleId))
      issueIds.add(issue.id)
      assert.ok(Array.isArray(issue.passages) && issue.passages.length > 0)
      const spans = new Set()
      for (const { sceneId, quote, utf16Start } of issue.passages) {
        const text = scenesById.get(sceneId)
        const at = text?.indexOf(quote) ?? -1
        assert.ok(label(sceneId) && typeof quote === 'string' && quote.trim() && at >= 0,
          'reference passage missing from manuscript')
        assert.ok(utf16Start === undefined ? text.indexOf(quote, at + 1) < 0 :
          Number.isSafeInteger(utf16Start) && utf16Start >= 0 && text.startsWith(quote, utf16Start),
        'provide the exact utf16Start for repeated passages')
        const span = JSON.stringify([sceneId, utf16Start ?? at, quote.length])
        assert.ok(!spans.has(span), 'the same reference cannot cover both sides')
        spans.add(span)
      }
      const signature = JSON.stringify([issue.ruleId, [...spans].sort()])
      assert.ok(!citations.has(signature), 'duplicate reference issue')
      citations.add(signature)
    }
    const session = new ManuscriptSession()
    let revision = await session.submit(manuscript)
    if (continuity) {
      const result = await session.analyzeContinuity(revision)
      assert.equal(result.analysisDelta.priority, 'deep')
      assert.ok(!result.analysisDelta.diagnostics.some(d => d.code === 'retained_budget_exhausted'))
      revision = result.revision
    } else {
      await drain(session, revision, { requireNarrative: false })
    }
    const review = await session.editorialReview(revision, { stage, maxNotes })
    assert.equal(review.revision, revision)
    assert.equal(review.feedbackSequence, 0)
    const work = randomUUID()
    packet.manuscripts.push({ work, scenes: scenes.map(({ id, text }) => ({ id, text })) })
    key.works.push({ work, hash, issues, eligible: review.eligibleNotes, coverage: review.coverage })
    const conflictRules = new Set(issues.filter(i => i.passages.some(p => p.role === 'conflict')).map(i => i.ruleId))
    for (const { finding, whyItMatters, revisionOption, limitation } of review.notes) {
      const id = randomUUID()
      const { message, ruleId, fingerprint, evidence } = finding
      const passages = evidence.map(({ sceneId, quote, role, range }) => {
        assert.equal(scenesById.get(sceneId)?.slice(range.utf16Start, range.utf16End), quote)
        return { sceneId, quote, role, range }
      })
      const matches = issues.filter(issue => issue.ruleId === ruleId &&
        issue.passages.every(p => passages.some(e => e.sceneId === p.sceneId &&
          (!p.role || e.role === p.role) && (p.utf16Start === undefined ? e.quote.includes(p.quote) :
            e.range.utf16Start <= p.utf16Start && e.quote.startsWith(p.quote, p.utf16Start - e.range.utf16Start)))))
      const expectedConflict = conflictRules.has(ruleId)
      key.notes.push({ id, work, ruleId, fingerprint, roles: passages.map(p => p.role), expectedConflict,
        matches: matches.map(issue => issue.id) })
      packet.notes.push({ id, work, message, passages, whyItMatters, revisionOption, limitation,
        verdict: null, justified: null, actionable: null, harmful: null })
    }
  }
  packet.manuscripts.sort((a, b) => a.work.localeCompare(b.work))
  packet.notes.sort((a, b) => a.id.localeCompare(b.id))
  return { key, packet }
}

function summarize(works, notes, votes, rule) {
  const evidence = new Map(works.map(w => [w.work, new Set()]))
  let useful = 0, harmful = 0, justified = 0, actionable = 0, disputed = 0, falseAlarms = 0, harmfulFalseAlarms = 0
  const reached = new Set()
  const harmed = new Set()
  let bothSides = 0, paired = 0
  for (const note of notes) {
    const rows = votes.get(note.id)
    const all = test => rows.every(test)
    const supported = all(r => r.justified)
    const usable = all(r => r.actionable)
    const harm = rows.some(r => r.harmful)
    if (supported) justified++
    if (usable) actionable++
    const falseAlarm = all(r => r.verdict === 'incorrect')
    if (falseAlarm) falseAlarms++
    if (falseAlarm && harm) harmfulFalseAlarms++
    if (harm) {
      harmful++
      harmed.add(note.work)
    }
    if (note.expectedConflict || note.roles.includes('conflict')) {
      paired++
      if (note.roles.includes('primary') && note.roles.includes('conflict') && supported && note.matches.length) bothSides++
    }
    if (!all(r => r.verdict === rows[0].verdict && r.harmful === rows[0].harmful &&
        r.justified === rows[0].justified && r.actionable === rows[0].actionable)) disputed++
    if (supported && usable && !harm && all(r => r.verdict === 'useful')) {
      useful++
      for (const issue of note.matches) evidence.get(note.work).add(issue)
    }
    reached.add(note.work)
  }
  let issues = 0, recovered = 0, controls = 0, flaggedControls = 0
  for (const work of works) {
    const expected = work.issues.filter(i => !rule || i.ruleId === rule)
    issues += expected.length
    recovered += evidence.get(work.work).size
    if (work.issues.length === 0) {
      controls++
      if (reached.has(work.work)) flaggedControls++
    }
  }
  const rate = (count, total = notes.length) => total ? count / total : null
  return { notes: notes.length, worksWithNotes: reached.size, useful, justified, actionable, harmful, disputed,
    usefulRate: rate(useful), harmfulRate: rate(harmful), evidenceRate: rate(justified), actionableRate: rate(actionable),
    falseAlarms, harmfulFalseAlarms, falseAlarmRate: rate(falseAlarms), harmfulFalseAlarmRate: rate(harmfulFalseAlarms),
    controlAlertRate: rate(flaggedControls, controls), worksWithHarm: harmed.size, paired, bothSides, twoSidedRate: rate(bothSides, paired), issues, recovered, missed: issues - recovered, groundedRecall: rate(recovered, issues), controls, flaggedControls }
}

export function score(key, reviews) {
  const reviewers = new Set()
  const votes = new Map(key.notes.map(n => [n.id, []]))
  assert.ok(Array.isArray(reviews) && reviews.length >= 2, 'two independent reviewers required')
  for (const { reviewer, notes, stage } of reviews) {
    assert.equal(stage, key.stage)
    assert.ok(label(reviewer) && reviewer.trim() === reviewer && !reviewers.has(reviewer.toLowerCase()), 'duplicate or missing reviewer')
    reviewers.add(reviewer.toLowerCase())
    assert.ok(Array.isArray(notes))
    assert.equal(notes.length, votes.size, 'incomplete review')
    const seen = new Set()
    for (const row of notes) {
      assert.ok(votes.has(row.id) && !seen.has(row.id), 'unknown or duplicate note')
      assert.ok(verdicts.has(row.verdict) && ['justified', 'actionable', 'harmful'].every(k => typeof row[k] === 'boolean'),
        'complete all ratings before scoring')
      seen.add(row.id)
      votes.get(row.id).push(row)
    }
  }
  const byId = new Map()
  for (const note of key.notes) {
    const list = byId.get(note.ruleId) ?? []
    list.push(note)
    byId.set(note.ruleId, list)
  }
  const rules = new Set([...byId.keys(), ...key.works.flatMap(w => w.issues.map(i => i.ruleId))])
  const byRule = Object.fromEntries([...rules].sort().map(rule => {
    const results = summarize(key.works, byId.get(rule) ?? [], votes, rule)
    const gate = key.gate
    if (gate) {
      results.defaultCandidate = results.worksWithNotes >= gate.minWorks &&
        results.controls >= gate.minControls && results.issues >= gate.minIssues &&
        results.usefulRate !== null && results.groundedRecall !== null && results.harmfulRate !== null &&
        results.usefulRate >= gate.minUsefulRate && results.groundedRecall >= gate.minRecall &&
        results.harmfulRate <= gate.maxHarmRate &&
        (gate.maxControlRate === undefined || results.controlAlertRate <= gate.maxControlRate) &&
        (!results.paired || results.twoSidedRate >= gate.minUsefulRate)
    }
    return [rule, results]
  }))
  return { stage: key.stage, maxNotes: key.maxNotes, gate: key.gate, reviewers: reviewers.size, manuscripts: key.works.length,
    eligible: key.works.reduce((n, w) => n + w.eligible, 0),
    ...summarize(key.works, key.notes, votes), byRule }
}

export function continuityStudy(corpus, labels, manifest) {
  const works = new Map(rawWorks(corpus).map(w => [w.id, w]))
  const issues = new Map(labels.items.map(i => [i.id, i]))
  const ruleId = 'NL-NARRATIVE-DEPENDENCY'
  return { stage: 'development', continuity: true, developmentHashes: [], works: manifest.included.map(({ id, sha256 }) => {
    const { scenes } = works.get(id)
    assert.equal(digest(joined(scenes)), sha256)
    const gold = issues.get(id)
    assert.ok(gold)
    const reference = choices => {
      for (const quote of choices) {
        const occurrences = scenes.filter(scene => scene.text.includes(quote))
        if (occurrences.length === 1 && occurrences[0].text.indexOf(quote) === occurrences[0].text.lastIndexOf(quote)) {
          return { sceneId: occurrences[0].id, quote }
        }
      }
      assert.fail('missing or ambiguous reference in ' + id)
    }
    const authored = gold.category === 'negative' ? [] : [{ id: gold.category, ruleId,
      passages: [reference(gold.claim), reference(gold.opposition), ...gold.additional.map(q => reference([q]))] }]
    return { manuscript: { documentId: id, scenes, configuration: { rules: [ruleId], nli: 'disabled' } }, issues: authored }
  }) }
}

const load = path => JSON.parse(readFileSync(path, 'utf8'))
if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  const [operation, file, ...args] = process.argv.slice(2)
  if (operation === 'prepare' || operation === 'continuity') {
    const study = operation === 'continuity'
    assert.equal(args.length, study ? 3 : 1)
    const input = study ? continuityStudy(file, load(args[1]), load(args[2])) : load(file)
    const { key, packet } = await prepare(input)
    for (const [name, value] of Object.entries({ key, packet })) {
      writeFileSync(args[0] + '.' + name + '.json', JSON.stringify(value, null, 2) + '\n', { flag: 'wx', mode: 0o600 })
    }
  } else {
    assert.equal(operation, 'score')
    console.log(JSON.stringify(score(load(file), args.map(load)), null, 2))
  }
}
