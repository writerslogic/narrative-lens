const assert = require('node:assert/strict')
const { test } = require('node:test')
const { createHash } = require('node:crypto')
const { analyzeManuscriptContinuity, extractContinuityObservations, ManuscriptSession } = require('../../index.js')

const first = 'At noon, Inez remained inside the archive.'
const concurrent = 'At the same moment, Inez stood on the courthouse roof two miles from the archive.'
const after = 'The next morning, Inez stood on the courthouse roof two miles from the archive.'
const nested = 'At the same moment, Inez stood on the courthouse roof directly above the archive.'
const negated = 'At the same moment, Inez was not on the courthouse roof two miles from the archive.'
const manuscript = text => ({ documentId: 'continuity-projection', scenes: [
  { id: 'archive', text: first }, { id: 'roof', text },
], configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } })
const options = { model: 'contract-test' }
const ref = (passage, quote) => ({ passage, quote })
const endpoint = (text, assignment) => ({
  source: text, subject: 'Inez', assignment,
  role: 'presence', phase: 'asserted_state', value: 'present', authority: 'narration',
})
function completion(data) {
  if (data.observations) data = { observations: data.observations.map(row => {
    if (!row || row.qualifiers) return row
    const { passage, source, predicate, role, time, path, boundary, completion, locationReference } = row
    const subject = row.knower ?? row.item ?? row.occupant ?? row.mover
    const value = row.content ?? row.holder ?? row.place
    const assignment = typeof value === 'string' ? ref(passage, value) : value
    const cues = { time, direction: ref(passage, path), boundary, completion: ref(passage, completion),
      locative: ref(passage, locationReference) }
    const qualifiers = Object.entries(cues).filter(([, cue]) => cue?.quote).map(([kind, cue]) => ({ kind, ...cue }))
    return { passage, source, predicate, role, subject, assignment, qualifiers }
  }) }
  return { choices: [{ finish_reason: 'stop', message: { content: JSON.stringify(data) } }] }
}

test('independent extraction keeps complete propositions and separates source grounding from support', async () => {
  const topic = 'that the foreman left the sealed letter in the left drawer before anybody returned to the depot'
  const known = `At noon, Inez knew ${topic}.`
  const denied = 'At dawn, Asha did not know who signed the dispatch.'
  const text = `${known} ${denied}`
  const book = { documentId: 'observation-reading', scenes: [{ id: 'depot', text }] }
  const positive = { role: 'access', passage: 1, source: `Inez knew ${topic}`,
    knower: 'Inez', content: topic, predicate: 'knew', time: ref(1, 'At noon') }
  const negative = { role: 'access', passage: 2, source: 'Asha did not know who signed the dispatch',
    knower: 'Asha', content: 'who signed the dispatch', predicate: 'did not know', time: ref(2, 'At dawn') }
  const calls = []
  const result = await extractContinuityObservations(book, async request => {
    const name = request.response_format.json_schema.name
    calls.push(name)
    if (name === 'lens_observations') return completion({ observations: [positive, negative,
      { ...negative, content: 'who burned the dispatch' }, negative] })
    assert.equal(name, 'lens_support')
    return completion({ support: [{ observation: 1, effect: 'holds', authority: 'narration', time: 'applies' },
      { observation: 2, effect: 'unknown', authority: 'narration', time: 'different_event' },
      { observation: 4, effect: 'holds', authority: 'narration', time: 'applies' }] })
  }, options)
  assert.deepEqual(calls, ['lens_observations', 'lens_support'])
  assert.deepEqual(result.readings.map(r => r.status), ['supported', 'unresolved_meaning', 'unresolved_provenance', 'unresolved_relationship'])
  const [verified, rejected, missing] = result.readings
  assert.equal(verified.state.assignment.quote, topic)
  assert.equal(verified.applicableTime.quote, 'At noon')
  assert.equal(rejected.applicableTime, null)
  assert.equal(missing.grounding.assignment, null)
  for (const witness of [verified.state.source, verified.state.assignment, verified.applicableTime]) {
    assert.equal(Buffer.from(text).subarray(...witness.span).toString(), witness.quote)
  }
})

test('observation frames recover a unique misnumbered clause and preserve ambiguity across repetitions', async () => {
  const content = 'that the tide had scattered the timber'
  const state = `Mina knew ${content}`
  const frame = { role: 'access', passage: 1, source: state, predicate: 'knew', subject: 'Mina',
    assignment: ref(1, content), qualifiers: [{ kind: 'time', passage: 1, quote: 'At dawn' }] }
  const first = 'The rain stopped.'
  for (const repeated of [false, true]) {
    const text = `${first} At dawn, ${state}.${repeated ? ` At twilight, ${state}.` : ''}`
    const result = await extractContinuityObservations({ documentId: 'source-binding', scenes: [{ id: 's', text }] },
      async request => {
        const { name, schema } = request.response_format.json_schema
        if (name === 'lens_observations') {
          assert.deepEqual(schema.properties.observations.items.properties.role.enum,
            ['access', 'custody', 'presence', 'presence_reference', 'placement_change'])
          return completion({ observations: [frame] })
        }
        assert.equal(name, 'lens_support')
        return completion({ support: [{ observation: 1, effect: 'holds', authority: 'narration', time: 'applies' }] })
      }, options)
    const [reading] = result.readings
    assert.equal(reading.status, repeated ? 'unresolved_provenance' : 'supported')
    if (!repeated) {
      assert.equal(reading.grounding.reportedPassage, 1)
      assert.equal(reading.state.assignment.passage, 2)
      assert.equal(reading.applicableTime.quote, 'At dawn')
    }
  }
})

test('an edit retracts an in-flight independent observation extraction', async () => {
  const session = new ManuscriptSession()
  const revision = await session.submit(manuscript(concurrent))
  let started, release
  const begun = new Promise(resolve => { started = resolve })
  const pending = new Promise(resolve => { release = resolve })
  const extraction = session.extractContinuityObservations(revision, (_request, { signal }) => {
    started(signal)
    return pending
  }, options)
  const rejected = assert.rejects(extraction, { name: 'AbortError' })
  const signal = await begun
  const edit = await session.update(revision, { kind: 'replace', scene: { id: 'roof', text: after } })
  assert.equal(signal.aborted, true)
  release(completion({ observations: [] }))
  await rejected
  assert.equal((await session.currentReport())[0], edit.revision)
})

test('provider transport failure surfaces separately from an invalid model result', async () => {
  const book = manuscript(concurrent)
  const unavailable = new TypeError('completion transport unavailable')
  await assert.rejects(extractContinuityObservations(book, async () => { throw unavailable }, options), unavailable)
  const malformed = await extractContinuityObservations(book, async () => completion({ noObservationsField: [] }), options)
  assert.deepEqual(malformed.readings, [])
  assert.deepEqual(malformed.models.map(({ stage, invalid }) => [stage, invalid]), [['observations', true]])
})

test('independent location readings verify the referent and polarity of a locative reference', async () => {
  const text = 'Ren had searched the station; the trunk was not there. The annex was cold.'
  const book = { documentId: 'location-reference', scenes: [{ id: 'station', text }] }
  for (const [place, effect, expected] of [
    [ref(1, 'the station'), 'denies', 'supported'],
    [ref(1, 'the station'), 'holds', 'unresolved_relationship'],
    [ref(2, 'The annex'), 'denies', 'unresolved_provenance'],
  ]) {
    const result = await extractContinuityObservations(book, async request => {
      const name = request.response_format.json_schema.name
      if (name === 'lens_observations') return completion({ observations: [{ role: 'presence_reference', passage: 1,
        source: 'the trunk was not there', occupant: 'the trunk', predicate: 'was not', place, locationReference: 'there', time: ref(0, '') }] })
      assert.equal(name, 'lens_support')
      assert.match(request.messages[1].content, /"kind":"locative_reference"/u)
      return completion({ support: [{ observation: 1, effect, authority: 'narration', time: 'uncertain' }] })
    }, options)
    const [reading] = result.readings
    assert.equal(reading.status, expected)
    if (reading.status === 'supported') {
      assert.equal(reading.state.effect, 'denies')
      assert.equal(reading.state.assignment.quote, 'the station')
      assert.equal(reading.grounding.reference.expression.quote, 'there')
    }
  }
})

test('custody projection recovers a governing verb phrase and rejects an exact but misbound object', async () => {
  const picked = 'Mara put out her hand and picked the ring up.'
  const passed = 'Mara carried a lamp past the key.'
  const bank = { documentId: 'literal-arguments', scenes: [{ id: 'walk', text: `${picked} ${passed}` }] }
  const readings = [
    { role: 'custody', passage: 1, source: picked.slice(0, -1), holder: 'Mara',
      item: 'the ring', predicate: 'picked the ring up', time: ref(0, '') },
    { role: 'custody', passage: 2, source: passed.slice(0, -1), holder: 'Mara',
      item: 'the key', predicate: 'carried a lamp past', time: ref(0, '') },
  ]
  const result = await extractContinuityObservations(bank, async request => {
    if (request.response_format.json_schema.name === 'lens_observations') return completion({ observations: readings })
    const data = request.messages[1].content.split('\n\nSource passages\n')[0].split('\n')[1]
    assert.deepEqual(JSON.parse(data).map(row => row.observation), [1])
    return completion({ support: [{ observation: 1, effect: 'starts', authority: 'narration', time: 'uncertain' }] })
  }, options)
  assert.equal(result.readings[0].predicate.quote, 'picked')
  assert.equal(result.readings[0].state.effect, 'starts')
  assert.equal(result.readings[0].status, 'supported')
  assert.equal(result.readings[1].status, 'unresolved_relationship')
  assert.equal(result.readings[1].grounding.subject.quote, 'the key')
})

test('literal contact proposes custody with the whole item phrase and separately checked authority', async () => {
  const topic = 'both his missing leather bags of gold'
  for (const [prefix, authority] of [['As he stood there', 'narration'], ['As he imagined it', 'embedded']]) {
    const text = `${prefix}, he had ${topic} under his arm.`
    const result = await extractContinuityObservations({ documentId: 'bounded-contact', scenes: [{ id: 'room', text }] },
      request => {
        if (request.response_format.json_schema.name === 'lens_observations') return completion({ observations: [] })
        assert.equal(request.response_format.json_schema.name, 'lens_support')
        const grounded = JSON.parse(request.messages[1].content.split('\n\nSource passages\n')[0].split('\n')[1])
        assert.equal(grounded[0].source, `he had ${topic} under his arm`)
        assert.equal(grounded[0].role, 'custody')
        return completion({ support: [{ observation: 1, effect: 'holds', authority, time: 'uncertain' }] })
      }, options)
    const [reading] = result.readings
    assert.equal(reading.status, 'supported')
    assert.equal(reading.state.authority, authority)
    assert.equal(reading.state.subject.quote, topic)
    assert.equal(reading.state.assignment.span[0], prefix.length + 2)
  }
})

test('a unique event cue cannot override separate supported times or come from an unrelated passage', async () => {
  const left = 'On Monday, Mara held the key.'
  const unrelated = 'The first inspection happened in the lobby.'
  const right = 'On Tuesday, Mara did not hold the key.'
  const book = { documentId: 'custody-time-scope', scenes: [
    { id: 'room', text: `${left} ${unrelated} ${right}` },
  ] }
  const observation = (passage, text, day, predicate) => ({ role: 'custody', passage,
    source: text.slice(0, -1), holder: 'Mara', item: 'the key', predicate, time: ref(passage, day) })
  const rows = [observation(1, left, 'On Monday', 'held'), observation(3, right, 'On Tuesday', 'did not hold')]
  for (const validatedTime of [true, false]) {
    const result = await analyzeManuscriptContinuity(book, async request => {
      switch (request.response_format.json_schema.name) {
        case 'lens_observations': return completion({ observations: rows })
        case 'lens_support': return completion({ support: rows.map((_, i) => ({
          observation: i + 1, effect: i === 0 ? 'holds' : 'denies', authority: 'narration', time: validatedTime ? 'applies' : 'uncertain',
        })) })
        case 'lens_link': {
          const [pair] = JSON.parse(request.messages[1].content.split('State transcriptions\n')[1])
          assert.equal(pair.a.applicableTime?.quote, validatedTime ? 'On Monday' : undefined)
          assert.equal(pair.b.applicableTime?.quote, validatedTime ? 'On Tuesday' : undefined)
          return completion({ links: [{ pair: 1, identity: 'same', identityCue: ref(1, 'the key'),
            alignment: 'same', alignmentCue: ref(3, 'Mara'), meaningA: 'supported', meaningB: 'supported',
            authorityA: 'narration', authorityB: 'narration', timing: 'a_covers_b', clock: 'unique_occurrence',
            clockCue: ref(2, 'The first inspection'), interference: 'none', interferenceCue: ref(0, ''),
          }] })
        }
        default: throw new Error('Unexpected completion request')
      }
    }, { ...options, strategy: 'observations', witnessPairs: [{ a: 1, b: 3 }] })
    assert.equal(result.trace.pairs[0].outcome, validatedTime ? 'different_story_instants' : 'unbound_occurrence')
    assert.equal(result.trace.findings.length, 0)
  }
})

test('an independently read custody transition prevents an unsupported persistence warning', async () => {
  const book = { documentId: 'retained-custody', scenes: [{
    id: 'office', text: 'Mara still did not hold the key. Mara picked the key up. Mara held the key during the final check.',
  }] }
  const observation = (passage, source, predicate) => ({ role: 'custody', passage, source,
    holder: 'Mara', item: 'the key', predicate, time: ref(0, '') })
  const rows = [
    observation(1, 'Mara still did not hold the key', 'did not hold'),
    observation(2, 'Mara picked the key up', 'picked'),
    observation(3, 'Mara held the key during the final check', 'held'),
  ]
  const result = await analyzeManuscriptContinuity(book, async request => {
    switch (request.response_format.json_schema.name) {
      case 'lens_observations': return completion({ observations: rows })
      case 'lens_support':
        return completion({ support: ['denies', 'starts', 'holds'].map((effect, i) => ({
          observation: i + 1, effect, authority: 'narration', time: 'uncertain',
        })) })
      case 'lens_link':
        return completion({ links: [{ pair: 2, identity: 'same', identityCue: ref(1, 'the key'),
          alignment: 'same', alignmentCue: ref(3, 'Mara'), meaningA: 'supported', meaningB: 'supported',
          authorityA: 'narration', authorityB: 'narration', timing: 'a_covers_b', clock: 'continuation',
          clockCue: ref(1, 'still'), interference: 'none', interferenceCue: ref(0, ''),
        }] })
      default: throw new Error('Unexpected completion request')
    }
  }, { ...options, strategy: 'observations', witnessPairs: [{ a: 1, b: 2 }, { a: 1, b: 3 }] })
  const pair = result.trace.pairs.find(p => p.a === 1 && p.b === 3)
  assert.equal(pair.outcome, 'intervening_change_requires_resolution')
  assert.equal(pair.assumptions.interveningTransition.source.quote, 'Mara picked the key up')
  assert.equal(result.trace.findings.length, 0)
})

test('knowledge in a relative clause binds to its Graph antecedent and to the same recurring visits', async () => {
  const left = 'Their silence troubled Asha, who was regularly taking tea with Inez, quite unaware that Lina missed her.'
  for (const [lead, knower, authority, expected, variant] of [
    ['At every one of those visits', 'who', 'narration', 1],
    ['At every one of those visits', 'Asha', 'narration', 1],
    ['After those visits', 'Asha', 'narration', 0],
    ['At every one of those visits', 'Asha', 'belief', 0],
    ['At every one of those visits', 'Asha', 'narration', 0, 'incomplete_content'],
    ['At every one of those visits', 'Asha', 'narration', 0, 'other_visits'],
  ]) {
    const prefix = authority === 'belief' ? 'I imagined that ' : ''
    const first = variant === 'other_visits' ? 2 : 1
    const second = first + 1
    const source = variant === 'incomplete_content' ? left.replace('her.', 'her work.') :
      variant === 'other_visits' ? 'Asha made three June hospital visits. In April their silence troubled Asha, who was regularly walking alone, quite unaware that Lina missed her.' : left
    const bookText = `${prefix}${source} ${lead} Asha was aware Lina missed her.`
    const book = { documentId: 'repeated-meetings', scenes: [{ id: 'room', text: bookText }] }
    const result = await analyzeManuscriptContinuity(book, async request => {
      switch (request.response_format.json_schema.name) {
        case 'lens_observations': return completion({ observations: [
          { role: 'access', passage: first, source: 'quite unaware that Lina missed her', predicate: 'unaware',
            knower, content: 'that Lina missed her', time: ref(0, '') },
          { role: 'access', passage: second, source: 'Asha was aware Lina missed her', predicate: 'was aware',
            knower: 'Asha', content: 'Lina missed her', time: ref(0, '') },
        ] })
        case 'lens_support': return completion({ support: [
          { observation: 1, effect: 'denies', authority, time: 'uncertain' },
        ] })
        case 'lens_clause_observations':
          return completion({ observations: Array(request.response_format.json_schema.schema.properties.observations.minItems).fill(null) })
        case 'lens_link': return completion({ links: [{ pair: 1, identity: 'same', identityCue: ref(second, 'Asha'),
          alignment: 'same', alignmentCue: ref(second, 'Lina missed her'), meaningA: 'supported', meaningB: 'supported',
          authorityA: 'narration', authorityB: 'narration', timing: 'b_covers_a', clock: 'continuation',
          clockCue: ref(second, 'those visits'), interference: 'none', interferenceCue: ref(0, ''),
        }] })
        case 'lens_time_reference':
          return completion({ references: [{ query: 1, certainty: 'resolved',
            event: ref(first, first === 1 ? 'regularly taking tea with Inez' : 'regularly walking alone') }] })
        case 'lens_time_reference_choice':
          return completion({ resolutions: [{ query: 1, relation: 'same_event' }] })
        default: throw new Error('Unexpected completion request')
      }
    }, { ...options, strategy: 'observations', witnessPairs: [{ a: first, b: second }] })
    const [unaware] = result.trace.stateReadings
    assert.equal(result.trace.findings.length, expected)
    if (variant === 'incomplete_content') {
      assert.equal(unaware.status, 'unresolved_relationship')
      continue
    }
    assert.equal(unaware.status, 'supported')
    assert.equal(unaware.grounding.reference.antecedent.quote, 'Asha')
    assert.equal(unaware.state.value, 'lina missed her')
    assert.equal(unaware.state.authority, authority)
    if (expected) {
      const { assumptions } = result.trace.pairs[0]
      assert.equal(assumptions.coverageBasis, 'recurring_interval')
      assert.equal(assumptions.recurringEvent.quote, 'regularly taking tea with Inez')
      const timed = result.trace.findings[0].evidence.find(e => e.quote === `${lead} Asha was aware Lina missed her`)
      assert.ok(timed)
      assert.equal(bookText.slice(timed.range.utf16Start, timed.range.utf16End), timed.quote)
    }
  }
})

test('explicit awareness clauses supply observations even when the provider omits both', async () => {
  const left = 'Their silence troubled Asha, who was regularly taking tea with Inez, quite unaware that Lina missed her.'
  const right = 'At every one of those visits Asha was aware Lina missed her.'
  for (const { prefix, relation, expected, question } of [
    { prefix: '', relation: 'same_event', expected: 1 },
    { prefix: '', relation: 'different_event', expected: 0 },
    { prefix: 'In Lina’s fantasy, ', relation: 'same_event', expected: 0 },
    { prefix: '', relation: 'same_event', expected: 0, question: true },
  ]) {
    const text = `${prefix}${left} ${question ? right.slice(0, -1) + '?' : right}`
    const book = { documentId: 'observable-awareness', knownCharacters: ['Asha', 'Inez', 'Lina'],
      scenes: [{ id: 'room', text }] }
    const result = await analyzeManuscriptContinuity(book, request => {
      switch (request.response_format.json_schema.name) {
        case 'lens_observations': return completion({ observations: [] })
        case 'lens_clause_observations':
          return completion({ observations: Array(request.response_format.json_schema.schema.properties.observations.minItems).fill(null) })
        case 'lens_time_reference_choice': return completion({ resolutions: [{ query: 1, relation }] })
        default: throw new Error(`Unexpected completion request ${request.response_format.json_schema.name}`)
      }
    }, { ...options, strategy: 'observations' })
    const { findings, stateReadings } = result.trace
    assert.equal(findings.length, expected)
    assert.deepEqual(stateReadings.map(row => [row.grounding.frameFrom, row.state.effect]), prefix ? [['grammar', 'holds']] :
      question ? [['grammar', 'denies']] : [['grammar', 'denies'], ['grammar', 'holds']])
    if (expected) assert.ok(findings[0].evidence.some(e => e.role === 'context' && e.quote === 'regularly taking tea with Inez'))
  }
})

test('a temporal witness in a knowledge proof tracks cumulative source changes', async () => {
  const firstActivity = 'regularly taking tea with Inez at the café'
  const newActivity = 'regularly walking the quay with Inez'
  const unaware = activity => `Their silence troubled Asha, who was ${activity}, quite unaware that Lina missed her.`
  const aware = 'At every one of those visits Asha was aware Lina missed her.'
  const refersToTea = 'Those visits were the afternoon teas with Inez.'
  const refersToHospital = 'Those visits were her April visits to the hospital.'
  const scene = { id: 'room', text: `It was autumn 🍂. ${unaware(firstActivity)} ${aware} Asha paused. ${refersToTea}` }
  const book = { documentId: 'time-witness-edit', scenes: [scene] }
  const session = new ManuscriptSession()
  const run = async request => {
    const input = request.messages[1].content
    switch (request.response_format.json_schema.name) {
      case 'lens_observations': return completion({ observations: [
        { role: 'access', passage: 2, source: 'quite unaware that Lina missed her', predicate: 'unaware',
          knower: 'who', content: 'that Lina missed her', time: ref(0, '') },
        { role: 'access', passage: 3, source: 'Asha was aware Lina missed her', predicate: 'was aware',
          knower: 'Asha', content: 'Lina missed her', time: ref(0, '') },
      ] })
      case 'lens_time_reference_choice': return completion({ resolutions: [
        { query: 1, relation: input.includes(newActivity) || input.includes(refersToHospital) ? 'different_event' : 'same_event' },
      ] })
      default: throw new Error('Unexpected completion request')
    }
  }
  const analysis = { ...options, modelRevision: 'fixed-time-reader', strategy: 'observations', witnessPairs: [{ a: 2, b: 3 }] }
  const initial = await session.analyzeContinuity(await session.submit(book), run, analysis)
  assert.equal(initial.trace.findings.length, 1)
  const [finding] = initial.trace.findings
  const evidence = finding.evidence.find(row => row.quote === firstActivity)
  assert.ok(evidence)
  assert.equal(evidence.role, 'context')
  assert.equal(scene.text.slice(evidence.range.utf16Start, evidence.range.utf16End), firstActivity)
  assert.equal(Buffer.from(scene.text).subarray(evidence.range.byteStart, evidence.range.byteEnd).toString(), firstActivity)
  assert.deepEqual(initial.trace.pairs[0].context.map(row => row.evidence.quote), [firstActivity])
  assert.deepEqual((await session.currentReport())[1], initial.report)

  const clarification = scene.text.indexOf(refersToTea)
  const clarified = await session.update(initial.revision, { kind: 'text', sceneId: scene.id, start: clarification,
    end: clarification + refersToTea.length, replacement: refersToHospital })
  const resolved = await session.analyzeContinuity(clarified.revision, run, analysis)
  assert.equal(resolved.trace.findings.length, 0)
  assert.equal(resolved.trace.pairs[0].outcome, 'unverified_recurring_event')
  assert.equal(resolved.trace.models.find(call => call.stage === 'time_reference_choice').cacheHit, undefined)
  const reopened = await session.update(resolved.revision, { kind: 'text', sceneId: scene.id, start: clarification,
    end: clarification + refersToHospital.length, replacement: refersToTea })
  const original = await session.analyzeContinuity(reopened.revision, run, analysis)
  assert.deepEqual(original.report, initial.report)

  const start = scene.text.indexOf(firstActivity)
  const edited = await session.update(original.revision, { kind: 'text', sceneId: scene.id, start,
    end: start + firstActivity.length, replacement: newActivity })
  assert.ok(edited.removed.includes(finding.fingerprint))
  const reversed = await session.analyzeContinuity(edited.revision, run, analysis)
  assert.equal(reversed.trace.findings.length, 0)
  assert.equal(reversed.trace.pairs[0].outcome, 'unverified_recurring_event')

  const restoredActivity = 'regularly taking tea with Inez at the pâtisserie'
  const restored = await session.update(reversed.revision, { kind: 'text', sceneId: scene.id, start,
    end: start + newActivity.length, replacement: restoredActivity })
  const current = await session.analyzeContinuity(restored.revision, run, analysis)
  assert.equal(current.trace.findings.length, 1)
  assert.equal(current.trace.findings[0].evidence.find(row => row.role === 'context').quote, restoredActivity)
  const fresh = await analyzeManuscriptContinuity({ ...book, scenes: [{ ...scene,
    text: scene.text.replace(firstActivity, restoredActivity) }] }, run, analysis)
  assert.deepEqual(current.report, fresh.report)
})

test('time reference batches keep grounded activity choices separate from open searches', async () => {
  const activity = 'regularly taking tea with Inez'
  const book = { documentId: 'mixed-time-references', knownCharacters: ['Asha', 'Inez', 'Lina', 'Daria', 'Vera'], scenes: [
    { id: 'tea', text: `Their silence troubled Asha, who was ${activity}, quite unaware that Lina missed her. At every one of those visits Asha was aware Lina missed her.` },
    { id: 'walks', text: 'Their silence troubled Daria, who was regularly walking alone, quite unaware that Vera missed her. At every one of those visits Daria was aware Vera missed her.' },
  ] }
  const result = await analyzeManuscriptContinuity(book, request => {
    const { name, schema } = request.response_format.json_schema
    switch (name) {
      case 'lens_observations': return completion({ observations: [] })
      case 'lens_time_reference': {
        const items = schema.properties.references.items.anyOf ?? [schema.properties.references.items]
        const choices = items.find(item => item.properties.relation)
        assert.deepEqual(choices?.properties.query.enum, [1])
        assert.deepEqual(items.find(item => item.properties.event)?.properties.query.enum, [2])
        return completion({ references: [
          { query: 2, certainty: 'resolved', event: ref(3, 'regularly walking alone') },
          { query: 1, relation: 'same_event' },
        ] })
      }
      default: throw new Error(`Unexpected completion request ${name}`)
    }
  }, { ...options, strategy: 'observations', witnessPairs: [{ a: 1, b: 2 }, { a: 3, b: 4 }] })
  assert.deepEqual(result.trace.models.map(call => call.stage), ['observations', 'time_reference'])
  assert.deepEqual(result.trace.pairs.map(pair => pair.outcome), ['admitted', 'unverified_recurring_event'])
  assert.equal(result.trace.findings.length, 1)
  assert.ok(result.trace.findings[0].evidence.some(row => row.role === 'context' && row.quote === activity))
})

test('a forced move supports a location conflict only at its grounded completion', async () => {
  for (const variant of [
    {},
    { recovery: true },
    { recovery: true, incomplete: true, uncertainTime: true },
    { recovery: true, misordered: true, missingTime: true, uncertainTime: true },
    { recovery: true, wholePredicates: true, missingTime: true, uncertainTime: true },
    { recovery: true, wholePredicates: true, missingTime: true, supportOmitted: true },
    { recovery: true, supportOmitted: true, question: true, reason: 'interpretation_failed' },
    { recovery: true, incomplete: true, fantasy: true, reason: 'interpretation_failed' },
    { recovery: true, misbound: true, reason: 'interpretation_failed' },
    { incompleteMotion: true, reason: 'interpretation_failed' },
    { event: 'the kettle boiled', reason: 'unverified_transition_time' },
    { qualified: 'nearly ', reason: 'interpretation_failed' },
    { intervening: 'I stepped back in, and ', reason: 'unsupported_temporal_coverage' },
    { path: 'out of the scullery', reason: 'interpretation_failed' },
    { path: 'into the back pantry', directPlace: true, reason: 'interpretation_failed' },
    { enclosure: 'enclosed behind the shutter', reason: 'interpretation_failed' },
    { enclosure: 'enclosed behind the outer bolt', boundary: 'the inner bolt', reason: 'interpretation_failed' },
  ]) {
    const path = variant.path ?? 'out'
    const intro = variant.fantasy ? 'In Nessa’s fantasy, ' : variant.misordered ? 'Nessa laughed, ' : ''
    const boundary = variant.boundary ?? 'the bolt'
    const motion = `${intro}Nessa ${variant.qualified ?? ''}hurried me ${path}, ${variant.intervening ?? 'then '}slid ${boundary} behind me`
    const time = `At the very moment ${variant.event ?? 'the bolt slid home'}`
    const enclosure = variant.enclosure ?? 'enclosed behind the bolt'
    const state = `I stood inside the back pantry, ${enclosure}`
    const text = `${motion}. ${time} ${state}${variant.question ? '?' : '.'}`
    const book = { documentId: 'motion-at-a-boundary', scenes: [{ id: 'pantry', text }] }
    const displacement = { role: 'placement_change', passage: 1, source: motion, predicate: 'hurried', mover: 'me', path,
      place: ref(variant.directPlace ? 1 : 2, 'the back pantry'), boundary: ref(1, boundary),
      completion: `slid ${boundary} behind me`, time: ref(0, '') }
    const adjacentAction = variant.wholePredicates ? { role: 'custody', passage: 1, source: motion, predicate: 'slid',
      item: 'Nessa', holder: 'slid the bolt behind me', time: ref(0, '') } :
      { role: 'presence', passage: 1, source: 'slid the bolt behind me', predicate: 'slid',
        occupant: 'me', place: 'the bolt', time: ref(0, '') }
    const result = await analyzeManuscriptContinuity(book, async request => {
      switch (request.response_format.json_schema.name) {
        case 'lens_observations': return completion({ observations: [
          variant.recovery ? adjacentAction : displacement,
          { role: 'presence', passage: 2, source: state, predicate: 'stood',
            occupant: 'I', place: variant.wholePredicates ? 'stood inside the back pantry' : 'the back pantry',
            time: variant.missingTime ? ref(0, '') : ref(2, time) },
        ] })
        case 'lens_clause_observations': {
          const targets = JSON.parse(request.messages[1].content.split('\nClause segments to read, in order\n')[1])
          if (variant.misordered) {
            assert.deepEqual(targets.map(row => row.quote), ['Nessa laughed', 'Nessa hurried me out'])
            return completion({ observations: [displacement, null] })
          }
          if (variant.recovery) assert.deepEqual(targets.map(row => row.quote),
            variant.fantasy ? ['In Nessa’s fantasy', 'Nessa hurried me out'] : ['Nessa hurried me out'])
          if (variant.wholePredicates) return completion({ observations: [{ role: 'custody', passage: 1,
            source: 'Nessa hurried me out', predicate: 'hurried', item: 'Nessa', holder: 'me', time: ref(0, '') }] })
          if (variant.incomplete) return completion({ observations: targets.map(target => target.quote.startsWith('In ') ? null :
            { ...displacement, source: 'hurried me out', mover: 'Nessa', path: 'me',
              place: ref(1, 'hurried me out'), completion: 'hurried me out' }) })
          return completion({ observations: targets.map(() => variant.recovery
            ? variant.misbound ? adjacentAction : displacement : null) })
        }
        case 'lens_support': {
          const rows = JSON.parse(request.messages[1].content.split('\n\nSource passages\n')[0].split('\n')[1])
          const schema = request.response_format.json_schema.schema.properties.support
          assert.equal(schema.minItems, rows.length)
          assert.equal(schema.maxItems, rows.length)
          return completion({ support: variant.supportOmitted ? [] : rows.map(({ observation }) => ({
            observation, effect: 'holds', authority: 'narration', time: variant.uncertainTime ? 'uncertain' : 'applies',
          })) })
        }
        case 'lens_movement_support': {
          const movements = JSON.parse(request.messages[1].content.split('\n')[1])
          assert.doesNotMatch(request.messages[1].content, /I stood inside/u)
          if (variant.fantasy) assert.match(movements[0].passage, /^In Nessa’s fantasy/u)
          return completion({ movements: movements.map(({ observation }) => ({ observation, place: 'origin',
            completed: !variant.incompleteMotion, authority: 'narration', appliesAtCompletion: true })) })
        }
        case 'lens_link': return completion({ links: [{ pair: 1, identity: 'same', identityCue: ref(2, 'I'),
          alignment: 'same', alignmentCue: ref(2, 'the back pantry'), meaningA: 'supported', meaningB: 'supported',
          authorityA: 'narration', authorityB: 'narration', timing: 'same_instant', clock: 'simultaneity',
          clockCue: ref(2, time), interference: 'none', interferenceCue: ref(0, ''),
        }] })
        case 'lens_time_reference_choice':
          return completion({ resolutions: [{ query: 1, relation: variant.event ? 'different_event' : 'same_event' }] })
        default: throw new Error('Unexpected completion request')
      }
    }, { ...options, strategy: 'observations', witnessPairs: [{ a: 1, b: 2 }] })
    assert.equal(result.trace.findings.length, variant.reason ? 0 : 1)
    if (variant.reason) assert.equal(result.trace.pairs[0].outcome, variant.reason)
    else {
      const { assumptions } = result.trace.pairs[0]
      assert.equal(assumptions.coverageBasis, 'transition_completion')
      assert.equal(assumptions.linkBasis, 'verified_movement_and_enclosure')
      assert.equal(assumptions.completionEvent.quote, 'slid the bolt behind me')
      const moved = result.trace.stateReadings.find(row => row.state?.effect === 'ends')
      assert.equal(moved.state.subject.quote, 'me')
      if (variant.incomplete) assert.equal(moved.state.movement.inferred, true)
      if (variant.wholePredicates) {
        assert.equal(moved.state.movement.inferred, true)
        assert.equal(result.trace.stateReadings.find(row => row.grounding.reportedAssignment).state.assignment.quote,
          'the back pantry')
      }
      if (variant.supportOmitted) assert.ok(result.trace.stateReadings.some(row => row.verification?.basis === 'explicit_placement'))
      if (variant.misordered) {
        assert.equal(moved.grounding.targetClause.quote, 'Nessa hurried me out')
        assert.equal(moved.grounding.expectedClause.quote, 'Nessa laughed')
      }
      assert.ok(result.trace.findings[0].evidence.some(row => row.role === 'context' && row.quote === enclosure))
      for (const evidence of result.trace.findings[0].evidence) {
        assert.equal(text.slice(evidence.range.utf16Start, evidence.range.utf16End), evidence.quote)
      }
    }
  }
})

test('observation-first analysis links supported states and keeps competing scopes unresolved', async () => {
  const other = 'At the same moment, Inez stood outside the archive.'
  const book = manuscript(other)
  const observation = (passage, source, predicate, time) => ({ role: 'presence', passage, source,
    occupant: 'Inez', place: 'the archive', predicate, time: ref(passage, time) })
  const readings = [observation(1, 'Inez remained inside the archive', 'remained inside', 'At noon'),
    observation(2, 'Inez stood outside the archive', 'stood outside', 'At the same moment')]
  const run = rows => analyzeManuscriptContinuity(book, async request => {
    switch (request.response_format.json_schema.name) {
      case 'lens_observations':
        assert.match(request.messages[1].content, /^Extract clauses from passages 1, 2 only\./u)
        return completion({ observations: rows })
      case 'lens_support': return completion({ support: rows.map((row, i) => ({
        observation: i + 1, effect: row.passage === 1 ? 'holds' : 'denies', authority: i === 2 ? 'belief' : 'narration', time: 'applies',
      })) })
      case 'lens_link': return completion({ links: [{ pair: 1, identity: 'same', identityCue: ref(1, 'Inez'),
        alignment: 'same', alignmentCue: ref(2, 'the archive'), meaningA: 'supported', meaningB: 'supported',
        authorityA: 'narration', authorityB: 'narration', timing: 'same_instant', clock: 'simultaneity',
        clockCue: ref(2, 'At the same moment'), interference: 'none', interferenceCue: ref(0, ''),
      }] })
      default: throw new Error('Unexpected completion request')
    }
  }, { ...options, strategy: 'observations' })
  const supported = await run(readings)
  assert.equal(supported.trace.findings.length, 1)
  assert.deepEqual(supported.trace.models.map(call => call.stage), ['observations', 'support', 'link'])
  assert.equal(supported.trace.stateReadings.filter(row => row.status === 'supported').length, 2)

  const uncertain = await run([...readings, readings[1]])
  assert.equal(uncertain.trace.stateReadings.length, 3)
  assert.equal(uncertain.trace.findings.length, 0)
  assert.equal(uncertain.trace.outcome, 'interpretation_failed')
})

test('observation retrieval leaves unrelated passages unpaired', async () => {
  const book = { documentId: 'unrelated-passage-controls', scenes: [
    { id: 'canal', text: 'Heavy rain splashed across the canal.' },
    { id: 'hearth', text: 'Fresh oak crackled in the fireplace.' },
  ] }
  const result = await analyzeManuscriptContinuity(book, async () => assert.fail('There is no eligible pair'),
    { ...options, strategy: 'observations' })
  assert.deepEqual(result.trace.pairs, [])
  assert.deepEqual(result.trace.retrieval.exclusions, [{ reason: 'retrieval_no_context', a: 1, b: 2, last: 2 }])
  assert.equal(result.trace.retrieval.omittedExclusions, 0)
  assert.equal(result.trace.modelMs, null)
  assert.ok(result.trace.sourceMs > 0)
  assert.equal(result.trace.outcome, 'no_eligible_pairs')
})

test('the bounded shortlist covers literal custody near a grounded locative absence', async () => {
  const background = 'Rhea sorted the paper invoices for the warehouse ledger beside the window.'
  const absence = 'Rhea surveyed every shelf in the storeroom—and the brass seal was not there.'
  const contact = 'As she stood there, she held her brass seal in her hand.'
  const passages = [...Array(9).fill(background), absence, 'Rhea closed her eyes.', contact]
  const book = { documentId: 'custody-acquisition', scenes: [{ id: 'room', text: passages.join(' ') }] }
  const result = await analyzeManuscriptContinuity(book, request => {
    switch (request.response_format.json_schema.name) {
      case 'lens_observations': return completion({ observations: [] })
      case 'lens_clause_observations':
        return completion({ observations: Array(request.response_format.json_schema.schema.properties.observations.minItems).fill(null) })
      case 'lens_support': {
        const rows = JSON.parse(request.messages[1].content.split('\n\nSource passages\n')[0].split('\n')[1])
        return completion({ support: rows.map(({ observation, role }) => ({
          observation, effect: role === 'custody' ? 'holds' : 'denies', authority: 'narration', time: 'uncertain',
        })) })
      }
      default: throw new Error(`Unexpected completion request ${request.response_format.json_schema.name}`)
    }
  }, { ...options, strategy: 'observations' })
  assert.equal(result.trace.pairs.length, 8)
  assert.equal(result.trace.pairs.find(row => row.a === 10 && row.b === 12)?.retrievalBasis, 'physical_custody')
  const interpreted = result.trace.stateReadings.filter(row => row.status === 'supported')
  assert.deepEqual(interpreted.map(({ state }) => [state.role, state.effect, state.subject.quote]), [
    ['presence', 'denies', 'the brass seal'], ['custody', 'holds', 'her brass seal'],
  ])
  assert.equal(result.trace.findings.length, 0)
})

async function provider(request) {
  const prompt = request.messages[1].content
  const second = [concurrent, after, nested, negated].find(text => prompt.includes(text))
  const left = Number(new RegExp('(\\d+) ' + first.replace('.', '\\.')).exec(prompt)[1])
  const right = Number(new RegExp('(\\d+) ' + second.replace('.', '\\.')).exec(prompt)[1])
  switch (request.response_format.json_schema.name) {
    case 'lens_propose': return completion({ findings: [
      { claim: left, opposition: right, category: 'location' }, { claim: right, opposition: right, category: 'location' },
    ] })
    case 'lens_observe': return completion({ readings: [{ pair: 1,
      a: left < right ? endpoint(first, 'archive') : endpoint(second, 'courthouse roof'),
      b: left < right ? endpoint(second, 'courthouse roof') : endpoint(first, 'archive'),
    }] })
    case 'lens_link': return completion({ links: [{ pair: 1, identity: 'same', identityCue: ref(right, 'Inez'),
      alignment: 'exclusive', alignmentCue: ref(right, 'courthouse roof'),
      authorityA: 'narration', authorityB: 'narration', meaningA: 'supported', meaningB: 'supported',
      timing: second === after ? 'earlier_later' : 'same_instant', clock: 'simultaneity',
      clockCue: ref(right, 'At the same moment'), interference: 'none', interferenceCue: ref(0, ''),
    }] })
    default: throw new Error('Unexpected completion request')
  }
}

test('semantic continuity project and solver share current source coordinates after edits', async () => {
  const book = manuscript(concurrent)
  const session = new ManuscriptSession()
  const before = await session.submit(book)
  const initial = await session.analyzeContinuity(before, provider, options)
  assert.equal(initial.trace.outcome, 'finding_emitted')
  assert.equal(initial.trace.filters.invalid_pair, 1)
  assert.equal(initial.trace.findings.length, 1)
  assert.deepEqual(new Set(initial.trace.findings[0].evidence.map(e => e.sceneId)), new Set(['archive', 'roof']))
  assert.ok(initial.trace.graphMs > 0 && initial.trace.sourceMs >= initial.trace.graphMs)
  assert.ok(initial.trace.modelMs > 0 && initial.trace.solverMs > 0)

  book.scenes[1] = { id: 'roof', text: after }
  let edit = await session.update(initial.revision, { kind: 'replace', scene: book.scenes[1] })
  assert.ok(edit.removed.includes(initial.trace.findings[0].fingerprint))
  const resolved = await session.analyzeContinuity(edit.revision, provider, options)
  assert.equal(resolved.trace.outcome, 'unsupported_assumptions')
  assert.equal(resolved.trace.findings.length, 0)

  book.scenes.splice(1, 0, { id: 'watch', text: concurrent })
  edit = await session.update(resolved.revision, { kind: 'insert', index: 1, scene: book.scenes[1] })
  const relocated = await session.analyzeContinuity(edit.revision, provider, options)
  const fresh = await analyzeManuscriptContinuity(book, provider, options)
  assert.deepEqual(relocated.report, fresh.report)
  assert.equal(relocated.trace.findings.length, 1)
  assert.deepEqual(new Set(relocated.trace.findings[0].evidence.map(e => e.sceneId)), new Set(['archive', 'watch']))

  const reversed = await session.update(relocated.revision, { kind: 'move', sceneId: 'watch', index: 0 })
  book.scenes.unshift(book.scenes.splice(1, 1)[0])
  assert.ok(reversed.removed.includes(relocated.trace.findings[0].fingerprint))
  const rebound = await session.analyzeContinuity(reversed.revision, provider, options)
  assert.equal(rebound.trace.filters.unsupported_temporal_coverage, 1)
  assert.deepEqual(rebound.report, (await analyzeManuscriptContinuity(book, provider, options)).report)

  const restored = await session.update(rebound.revision, { kind: 'move', sceneId: 'watch', index: 1 })
  book.scenes.splice(1, 0, book.scenes.shift())
  const again = await session.analyzeContinuity(restored.revision, provider, options)
  assert.equal(again.trace.findings.length, 1)
  book.scenes[1] = { id: 'watch', text: negated }
  const corrected = await session.update(again.revision, { kind: 'replace', scene: book.scenes[1] })
  assert.ok(corrected.removed.includes(again.trace.findings[0].fingerprint))
  const afterNegation = await session.analyzeContinuity(corrected.revision, provider, options)
  assert.equal(afterNegation.trace.findings.length, 0)
  assert.deepEqual(afterNegation.report, (await analyzeManuscriptContinuity(book, provider, options)).report)
})

test('a pending semantic provider cannot publish over a newer manuscript revision', async () => {
  const session = new ManuscriptSession()
  const revision = await session.submit(manuscript(concurrent))
  let started
  const begun = new Promise(resolve => { started = resolve })
  let complete
  const result = new Promise(resolve => { complete = resolve })
  const old = session.analyzeContinuity(revision, (_request, { signal }) => {
    started(signal)
    return result
  }, options)
  const rejected = assert.rejects(old, { name: 'AbortError' })
  const signal = await begun
  const delta = await session.update(revision, { kind: 'replace', scene: { id: 'roof', text: after } })
  assert.equal(signal.aborted, true)
  complete(completion({ findings: [{ claim: 1, opposition: 2, category: 'location' }] }))
  await rejected
  assert.equal((await session.currentReport())[0], delta.revision)
  const current = await session.analyzeContinuity(delta.revision, provider, options)
  assert.equal(current.trace.findings.length, 0)
})

test('retained projection reuses only identical model requests and revalidates the current report', async () => {
  const book = manuscript(concurrent)
  book.configuration.limits = { modelInputBytes: 1600 }
  book.scenes.push({ id: 'margin', text: 'The wildflowers trembled in the breeze. '.repeat(26) + 'The path was steep.' })
  const calls = []
  const adapter = async request => {
    const stage = request.response_format.json_schema.name
    const text = request.messages[1].content
    calls.push(stage)
    return text.includes(first) ? provider(request) : completion({ findings: [] })
  }
  const session = new ManuscriptSession()
  const pinned = { ...options, modelRevision: 'fixture-v1' }
  const initial = await session.analyzeContinuity(await session.submit(book), adapter, pinned)
  assert.equal(initial.trace.findings.length, 1)
  assert.equal(initial.trace.models.some(call => call.cacheHit), false)
  assert.ok(initial.trace.modelCacheBytes > 0)
  calls.length = 0
  const repeated = await session.analyzeContinuity(initial.revision, adapter, pinned)
  assert.deepEqual(calls, [])
  assert.ok(repeated.trace.models.every(call => call.cacheHit))
  assert.equal(repeated.trace.modelMs, null)
  assert.ok(repeated.trace.sourceMs > 0 && repeated.trace.retainedStepMs > 0)
  assert.deepEqual(repeated.report, initial.report)

  book.scenes[2].text = book.scenes[2].text.replace('steep', 'muddy')
  const edited = await session.update(repeated.revision, { kind: 'replace', scene: book.scenes[2] })
  const retained = await session.analyzeContinuity(edited.revision, adapter, pinned)
  assert.deepEqual(calls, ['lens_propose'])
  assert.equal(retained.trace.findings.length, 1)
  const fresh = await analyzeManuscriptContinuity(book, adapter, options)
  assert.deepEqual(retained.report, fresh.report)
  assert.equal(fresh.trace.modelCacheBytes, 0)

  calls.length = 0
  const changedModel = await session.analyzeContinuity(retained.revision, adapter, { ...pinned, modelRevision: 'fixture-v2' })
  assert.ok(calls.includes('lens_observe'))
  assert.equal(changedModel.trace.models.some(call => call.cacheHit), false)

  calls.length = 0
  await session.clearCache()
  const afterClear = await session.analyzeContinuity(changedModel.revision, adapter, pinned)
  assert.equal(afterClear.trace.models.some(call => call.cacheHit), false)
  assert.ok(calls.includes('lens_observe'))
  assert.deepEqual(afterClear.report, fresh.report)
})

test('coincident time and different place names do not rule out nested locations', async () => {
  const result = await analyzeManuscriptContinuity(manuscript(nested), provider, options)
  assert.equal(result.trace.filters.unsupported_exclusivity, 1)
  assert.equal(result.trace.findings.length, 0)
})

test('opposite location claims require compatible spatial predicates', async () => {
  for (const [absence, placement, warnings] of [['inside', 'beside', 0], ['inside', 'at', 0], ['at', 'inside', 1]]) {
    const negative = `Nora was not ${absence} the cottage`
    const positive = `Nora stood ${placement} the cottage`
    const text = `At noon, ${negative}. At the same moment, ${positive}.`
    const book = { documentId: 'location-relations', scenes: [{ id: 'cottage', text }] }
    const result = await analyzeManuscriptContinuity(book, request => {
      switch (request.response_format.json_schema.name) {
        case 'lens_observations': return completion({ observations: [negative, positive].map((source, i) => ({
          passage: i + 1, role: 'presence', source, occupant: 'Nora', place: 'the cottage',
          predicate: i ? 'stood' : 'was not', time: ref(i + 1, i ? 'At the same moment' : 'At noon'),
        })) })
        case 'lens_support': return completion({ support: ['denies', 'holds'].map((effect, i) => ({
          observation: i + 1, effect, authority: 'narration', time: 'applies',
        })) })
        case 'lens_link': return completion({ links: [{ pair: 1, identity: 'same', identityCue: ref(1, 'Nora'),
          alignment: 'same', alignmentCue: ref(2, 'the cottage'), meaningA: 'supported', meaningB: 'supported',
          authorityA: 'narration', authorityB: 'narration', timing: 'same_instant', clock: 'simultaneity',
          clockCue: ref(2, 'At the same moment'), interference: 'none', interferenceCue: ref(0, ''),
        }] })
        default: throw new Error('Unexpected completion request')
      }
    }, { ...options, strategy: 'observations', witnessPairs: [{ a: 1, b: 2 }] })
    assert.equal(result.trace.findings.length, warnings)
    if (!warnings) assert.equal(result.trace.pairs[0].outcome, 'unsupported_spatial_relation')
  }
})

test('a compatible locative reading remains an alternative during conflict selection', async () => {
  const text = 'At noon, Nora stood at the cottage, looking toward the chapel. At the same moment, Nora stood there.'
  const book = { documentId: 'alternative-locative', scenes: [{ id: 'shore', text }] }
  const placements = [
    { role: 'presence', passage: 1, source: 'Nora stood at the cottage', predicate: 'stood',
      occupant: 'Nora', place: 'the cottage', time: ref(1, 'At noon') },
    ...['the chapel', 'the cottage'].map(place => ({ role: 'presence_reference', passage: 2, source: 'Nora stood there',
      predicate: 'stood', occupant: 'Nora', place: ref(1, place), locationReference: 'there', time: ref(2, 'At the same moment') })),
  ]
  const result = await analyzeManuscriptContinuity(book, request => {
    switch (request.response_format.json_schema.name) {
      case 'lens_observations': return completion({ observations: placements })
      case 'lens_support': return completion({ support: placements.map((_, i) => ({
        observation: i + 1, effect: 'holds', authority: 'narration', time: 'applies',
      })) })
      default: throw new Error('The alternative readings should reach the trace before any link inquiry')
    }
  }, { ...options, strategy: 'observations', witnessPairs: [{ a: 1, b: 2 }] })
  const [pair] = result.trace.pairs
  assert.equal(pair.outcome, 'multiple_interpretations')
  assert.deepEqual(new Set(pair.interpretations.map(row => row.b.assignment.quote)), new Set(['the cottage', 'the chapel']))
  assert.equal(result.trace.findings.length, 0)
})

test('a source that relates nested places cannot establish their equivalence', async () => {
  const denial = 'At the same moment, Inez was not inside the map room.'
  for (const [cue, expected] of [['The map room was in the archive.', 0], ['The map room was also known as the archive.', 1]]) {
    const book = manuscript(denial)
    book.scenes.push({ id: 'floor-plan', text: cue })
    const result = await analyzeManuscriptContinuity(book, async request => {
      switch (request.response_format.json_schema.name) {
        case 'lens_propose': return completion({ findings: [{ claim: 2, opposition: 1, category: 'location' }] })
        case 'lens_observe': return completion({ readings: [{ pair: 1,
          a: endpoint(first, 'archive'), b: { ...endpoint(denial, 'map room'), value: 'absent' },
        }] })
        case 'lens_link': return completion({ links: [{ pair: 1, identity: 'same', identityCue: ref(1, 'Inez'),
          alignment: 'same', alignmentCue: ref(3, cue), timing: 'same_instant', clock: 'simultaneity',
          clockCue: ref(2, 'At the same moment'), authorityA: 'narration', authorityB: 'narration',
          meaningA: 'supported', meaningB: 'supported', interference: 'none', interferenceCue: ref(0, ''),
        }] })
        default: throw new Error('Unexpected completion request')
      }
    }, options)
    assert.equal(result.trace.findings.length, expected)
    if (!expected) assert.equal(result.trace.filters.unsupported_state_correspondence, 1)
  }
})

test('first-person statements about the same enclosure preserve exact source coordinates', async () => {
  const inside = 'At noon, I stood inside Nora’s archive.'
  const outside = 'At that same moment, I stood outside Nora’s archive.'
  const at = outside.replace('outside', 'at')
  const book = tail => ({ documentId: 'first-person-enclosure', scenes: [{ id: 'entry', text: inside + ' ' + tail }],
    configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } })
  const observe = (tail, head = inside, assignment = "Nora's archive") => async request => {
    switch (request.response_format.json_schema.name) {
      case 'lens_propose': return completion({ findings: [{ claim: 2, opposition: 1, category: 'location' }] })
      case 'lens_observe': return completion({ readings: [{ pair: 1,
        a: { ...endpoint(head.replaceAll('’', "'"), assignment), subject: 'I' },
        b: { ...endpoint(tail.replaceAll('’', "'"), assignment), subject: 'I' },
      }] })
      case 'lens_link': return completion({ links: [{ pair: 1, identity: 'same', identityCue: ref(1, 'I'),
        alignment: 'same', alignmentCue: ref(2, "Nora's archive"), meaningA: 'supported', meaningB: 'supported',
        authorityA: 'narration', authorityB: 'narration', timing: 'same_instant', clock: 'simultaneity',
        clockCue: ref(2, 'At that same moment'), interference: 'none', interferenceCue: ref(0, ''),
      }] })
      default: throw new Error('Unexpected completion request')
    }
  }
  const result = await analyzeManuscriptContinuity(book(outside), observe(outside), options)
  assert.equal(result.trace.findings.length, 1)
  assert.equal(result.trace.pairs[0].assumptions.identityBasis, 'narrating_subject')
  assert.equal(result.trace.pairs[0].assumptions.spatialBasis, 'same_named_enclosure')
  assert.match(result.trace.findings[0].message, /inside Nora’s archive/)
  const source = book(outside).scenes[0].text
  for (const entry of result.trace.findings[0].evidence) {
    const { byteStart, byteEnd, utf16Start, utf16End } = entry.range
    assert.equal(Buffer.from(source).subarray(byteStart, byteEnd).toString(), entry.quote)
    assert.equal(source.slice(utf16Start, utf16End), entry.quote)
  }
  const compatible = await analyzeManuscriptContinuity(book(at), observe(at), options)
  assert.equal(compatible.trace.findings.length, 0)
  const nested = 'At that same moment, I stood outside the small office built inside Nora’s archive.'
  const unattached = await analyzeManuscriptContinuity(book(nested), observe(nested), options)
  assert.equal(unattached.trace.pairs[0].interpretations[0].grounding.b.reason, 'unbound_spatial_assignment')
  assert.equal(unattached.trace.findings.length, 0)
  const separate = book(outside)
  separate.scenes = [{ id: 'first-account', text: inside }, { id: 'second-account', text: outside }]
  const unbound = await analyzeManuscriptContinuity(separate, observe(outside), options)
  assert.equal(unbound.trace.filters.unsupported_identity, 1)
  assert.equal(unbound.trace.findings.length, 0)
  const diaryA = inside.slice(0, -1) + ' — Mira’s diary.'
  const diaryB = outside.slice(0, -1) + ' — Leon’s diary.'
  const attributed = book(diaryB)
  attributed.scenes[0].text = diaryA + ' ' + diaryB
  const viewpoints = await analyzeManuscriptContinuity(attributed, observe(diaryB, diaryA), options)
  assert.equal(viewpoints.trace.filters.unsupported_identity, 1)
  assert.equal(viewpoints.trace.findings.length, 0)
  const diarySame = diaryB.replace('Leon’s', 'Mira’s')
  attributed.scenes[0].text = diaryA + ' ' + diarySame
  const embedded = await analyzeManuscriptContinuity(attributed, observe(diarySame, diaryA, "Nora's archive — Mira's diary"), options)
  assert.equal(embedded.trace.filters.unsupported_identity, 1)
  assert.equal(embedded.trace.findings.length, 0)
})

test('a time anchor cannot skip an intervening change in story time', async () => {
  const book = manuscript(concurrent)
  book.scenes.splice(1, 0, { id: 'time-shift', text: 'The next morning the watch began.' })
  const result = await analyzeManuscriptContinuity(book, provider, options)
  assert.equal(result.trace.filters.unsupported_temporal_coverage, 1)
  assert.equal(result.trace.findings.length, 0)
})

test('the time of remembering does not make the remembered placement simultaneous', async () => {
  const inside = 'Inez stood inside the archive'
  const outside = 'Inez stood outside the archive'
  for (const side of ['neither', 'inside', 'outside']) {
    const placement = (name, clause) => side === name ? `Tomás recalled how ${clause} when they were children` : clause
    const second = side === 'outside' ? placement('outside', outside) : `${outside} and remembered how the bell had sounded years before`
    const book = manuscript(`At the same moment, ${second}.`)
    book.knownCharacters = ['Inez', 'Tomás']
    book.scenes[0].text = `At noon, ${placement('inside', inside)}.`
    const result = await analyzeManuscriptContinuity(book, request => {
      switch (request.response_format.json_schema.name) {
        case 'lens_observations': return completion({ observations: [inside, outside].map((source, i) => ({
          role: 'presence', passage: i + 1, source, predicate: 'stood', occupant: 'Inez', place: 'the archive',
          time: ref(i + 1, i ? 'At the same moment' : 'At noon'),
        })) })
        case 'lens_support': return completion({ support: ['holds', 'denies'].map((effect, i) => ({
          observation: i + 1, effect, authority: 'narration', time: 'applies',
        })) })
        case 'lens_link': return completion({ links: [{ pair: 1, identity: 'same', identityCue: ref(2, 'Inez'),
          alignment: 'same', alignmentCue: ref(2, 'the archive'), meaningA: 'supported', meaningB: 'supported',
          authorityA: 'narration', authorityB: 'narration', timing: 'same_instant', clock: 'simultaneity',
          clockCue: ref(2, 'At the same moment'), interference: 'none', interferenceCue: ref(0, ''),
        }] })
        default: assert.fail('Unexpected completion request')
      }
    }, { ...options, strategy: 'observations', witnessPairs: [{ a: 1, b: 2 }] })
    assert.equal(result.trace.findings.length, Number(side === 'neither'), side)
    assert.equal(result.trace.pairs[0].outcome, side === 'neither' ? 'admitted' : 'non_world_or_ambiguous_authority', side)
  }
})

test('author story clocks block a model from aligning different story instants', async () => {
  const book = manuscript(concurrent)
  book.scenes[0].chronology = { lane: 'main', key: 'day-01' }
  book.scenes[1].chronology = { lane: 'main', key: 'day-02' }
  const result = await analyzeManuscriptContinuity(book, provider, options)
  assert.equal(result.trace.filters.different_story_instants, 1)
  assert.equal(result.trace.findings.length, 0)
})

test('a repeated display name cannot override disjoint Graph identities', async () => {
  const book = manuscript(concurrent)
  const session = new ManuscriptSession()
  let revision = await session.submit(book)
  for (const scene of book.scenes) {
    const id = `inez-${scene.id}`
    const offset = scene.text.indexOf('Inez')
    const delta = await session.setUpstream(revision, { sceneId: scene.id, textRevision: 1, narrativeUtf16: {
      analysis: { candidates: [], conflicts: [], aggregates: [] },
      characters: [{ id, aliases: ['Inez'], gender: null, family: [] }],
      mentions: [{ id, kind: 'name', span: [offset, offset + 'Inez'.length] }],
      timeline: [], events: [], dialogue: { lines: [], unattributed: 0 }, knowledge: [],
    } })
    revision = delta.revision
  }
  const result = await session.analyzeContinuity(revision, provider, options)
  assert.deepEqual(result.trace.pairs[0].interpretations[0].a.entities, ['inez-archive'])
  assert.deepEqual(result.trace.pairs[0].interpretations[0].b.entities, ['inez-roof'])
  assert.equal(result.trace.filters.unsupported_identity, 1)
  assert.equal(result.trace.findings.length, 0)
})

test('a repeated time of day requires a date or a grounded reference to the same instant', async () => {
  const cases = [
    ['At noon in 2025', 'At noon in 2025', 0],
    ['At noon on 2025-02-03', 'At noon on 2025-02-03', 1],
    ['At noon on 2025-02-03', 'At the same moment on 2025-02-10', 0],
  ]
  for (const [earlier, later, expected] of cases) {
    const head = first.replace('At noon', earlier)
    const tail = concurrent.replace('At the same moment', later)
    const book = manuscript(tail)
    book.scenes[0].text = head
    const result = await analyzeManuscriptContinuity(book, async request => {
      const stage = request.response_format.json_schema.name
      if (stage === 'lens_observe') return completion({ readings: [{ pair: 1,
        a: endpoint(head, 'archive'), b: endpoint(tail, 'courthouse roof'),
      }] })
      const messages = request.messages.map(m => ({ ...m, content: m.content.replace(head, first).replace(tail, concurrent) }))
      return provider({ ...request, messages })
    }, options)
    assert.equal(result.trace.findings.length, expected)
    if (!expected) assert.equal(result.trace.filters.unsupported_temporal_coverage, 1)
  }
})

test('supported model alternatives survive projection with unresolved authority', async () => {
  const ambiguous = async request => {
    const result = await provider(request)
    if (request.response_format.json_schema.name !== 'lens_observe') return result
    const { readings } = JSON.parse(result.choices[0].message.content)
    const [row] = readings
    return completion({ readings: [row, { ...row, b: { ...row.b, authority: 'testimony' } }] })
  }
  const result = await analyzeManuscriptContinuity(manuscript(concurrent), ambiguous, options)
  assert.equal(result.trace.filters.multiple_interpretations, 1)
  assert.equal(result.trace.findings.length, 0)
  const selected = result.report.narrative.relations.find(r => r.kind === 'alternative')
  assert.ok(selected)
  const observations = result.report.narrative.observations
  assert.deepEqual(new Set([observations[selected.from].semantics.scope.kind, observations[selected.to].semantics.scope.kind]),
    new Set(['possible', 'testimony']))
})

test('an empty semantic projection preserves caller-supplied document evidence', async () => {
  const book = manuscript(after)
  const session = new ManuscriptSession()
  const initial = await session.submit(book)
  const sha256 = createHash('sha256').update(book.scenes.map(s => s.text).join('\n\n')).digest('hex')
  const { revision } = await session.setNarrativeEvidence(initial, {
    source: { extractionId: 'caller-document', sha256, scenes: await session.narrativeSourceScenes(initial) },
    statements: [{ id: 'caller-state', span: [0, first.length], fact: { role: 'event', thread: 'archive' },
      semantics: { scope: { kind: 'narrated' } } }], relations: [],
  })
  const result = await session.analyzeContinuity(revision, async () => completion({ findings: [] }), options)
  assert.equal(result.report.narrative.evidenceSource.extractionId, 'caller-document')
  const rows = await session.sceneObservations(result.revision, 'archive')
  assert.ok(rows.some(row => row.id === 'document/caller-state' && row.source.quote === first))
})

test('an action from memory requires the same grounded knowledge the text rules out', async () => {
  const negative = 'Alia still had no knowledge of the vault combination'
  const action = 'Alia recited the vault combination from memory'
  const result = await analyzeManuscriptContinuity({ documentId: 'memory', scenes: [
    { id: 'denial', text: `At noon, ${negative}.` }, { id: 'recital', text: `At that same moment, ${action}.` },
  ], configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } }, async request => {
    const row = (source, value) => ({ source, subject: 'Alia', assignment: 'vault combination',
      role: 'access', phase: 'asserted_state', value, authority: 'narration' })
    switch (request.response_format.json_schema.name) {
      case 'lens_propose': return completion({ findings: [{ claim: 2, opposition: 1, category: 'knowledge' }] })
      case 'lens_observe': return completion({ readings: [{ pair: 1, a: row(negative, 'absent'), b: row(action, 'present') }] })
      case 'lens_link': return completion({ links: [{ pair: 1, identity: 'same', identityCue: ref(1, 'Alia'),
        alignment: 'exclusive', alignmentCue: ref(1, 'no knowledge'), timing: 'same_instant',
        clock: 'unique_occurrence', clockCue: ref(2, 'At that same moment'), authorityA: 'narration', authorityB: 'narration',
        meaningA: 'supported', meaningB: 'supported', interference: 'none', interferenceCue: ref(0, ''),
      }] })
      default: throw new Error('Unexpected completion request')
    }
  }, options)
  assert.equal(result.trace.findings.length, 1)
  assert.match(result.trace.findings[0].message, /The action requires/)
  assert.ok(result.trace.admitted.statements.some(s => s.premises.some(p => p.fact.role === 'access')))
})

test('graph references recover distant pairs when the proposer omits them', async () => {
  const passages = ['Leona crossed the bridge at noon.', ...Array(13).fill('The wind rattled the shutters.'),
    'Leona had never crossed the bridge.']
  const book = { documentId: 'remote', scenes: [{ id: 'road', text: passages.join(' ') }] }
  const session = new ManuscriptSession()
  const base = await session.submit(book)
  const shortlist = await session.continuityCandidates(base)
  assert.ok(shortlist.pairs.some(p => p.a === 1 && p.b === 15))
  assert.ok(shortlist.pairs.every(p => Number.isFinite(p.score)))
  assert.ok(shortlist.pairs.length <= 8)
  const stop = AbortSignal.abort()
  await assert.rejects(session.continuityCandidates(base, { signal: stop }), { name: 'AbortError' })
  assert.equal(shortlist.revision, base)
  assert.deepEqual(await session.currentReport(), [base, null])
  await assert.rejects(session.continuityCandidates(base + 1))
  for (const strategy of ['paired', 'observations']) {
    const result = await analyzeManuscriptContinuity(book, async request => {
      const stage = request.response_format.json_schema.name
      if (stage === 'lens_propose') return completion({ findings: [] })
      if (stage === 'lens_observe') return completion({ readings: [] })
      return completion({ observations: [] })
    }, { ...options, strategy })
    const pair = result.trace.pairs.find(p => p.a === 1 && p.b === 15)
    assert.equal(pair?.retrievalBasis, 'graph_reference', JSON.stringify(result.trace.observations.slice(0, 8)))
    assert.equal(result.trace.findings.length, 0)
  }
})

test('opposite explicit placements share a verified instant only in the same story context', async () => {
  for (const [time, expected] of [['At the same moment', 1], ['A year later', 0]]) {
    const lines = ['Inez was in the archive', 'Inez was not in the archive']
    const book = { documentId: 'explicit-instant', scenes: [
      { id: 'one', text: `At noon, ${lines[0]}. ${time}, ${lines[1]}.` },
    ], configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } }
    const result = await analyzeManuscriptContinuity(book, async request => {
      switch (request.response_format.json_schema.name) {
        case 'lens_observations': return completion({ observations: lines.map((source, i) => ({
          role: 'presence', passage: i + 1, source, predicate: i ? 'was not in' : 'was in', occupant: 'Inez',
          place: 'the archive', time: ref(i + 1, i ? time : 'At noon'),
        })) })
        case 'lens_support': return completion({ support: ['holds', 'denies'].map((effect, i) => ({
          observation: i + 1, effect, authority: 'narration', time: 'applies',
        })) })
        case 'lens_link': return completion({ links: [] })
        default: throw new Error('Unexpected stage')
      }
    }, { ...options, strategy: 'observations' })
    assert.equal(result.trace.findings.length, expected, JSON.stringify(result.trace.filters))
    if (expected) assert.equal(result.trace.models.some(row => row.stage === 'link'), false)
  }
})

test('local Graph analysis verifies both witnesses for access, custody and presence without completions', async () => {
  const scene = { id: 'case', text: [
    'At noon, Inez was in the archive. At the same instant, Inez was not in the archive.',
    'At noon, Anna knew the code. At the same instant, Anna did not know the code.',
    'At noon, Anna held the key. At the same instant, Anna did not hold the key.',
  ].join(' ') }
  const book = { documentId: 'claims', scenes: [scene], configuration: { rules: ['NL-NARRATIVE-DEPENDENCY'] } }
  const result = await analyzeManuscriptContinuity(book)
  const { trace } = result
  assert.deepEqual(trace.models, [])
  assert.deepEqual(trace.pairs.map(p => p.domain), ['presence', 'access', 'custody'])
  assert.equal(trace.findings.length, 3)
  for (const finding of trace.findings) {
    const cites = finding.evidence.filter(e => e.role !== 'context')
    assert.ok(cites.some(e => e.role === 'primary') && cites.some(e => e.role === 'conflict'))
    for (const { range, quote } of cites) {
      assert.equal(Buffer.from(scene.text).subarray(range.byteStart, range.byteEnd).toString(), quote)
      assert.equal(scene.text.slice(range.utf16Start, range.utf16End), quote)
    }
  }
  const diagnostic = await analyzeManuscriptContinuity(book, undefined, { strategy: 'graph', witnessPairs: [{ a: 3, b: 4 }] })
  assert.equal(diagnostic.trace.findings.length, 1)
  assert.equal(diagnostic.trace.pairs[0].domain, 'access')
})

test('local continuity abstains on ambiguous world, entity, and temporal alignment', async () => {
  const claim = 'At noon, Anna held the key.'
  const opposition = 'At the same instant, Anna did not hold the key.'
  for (const second of [
    'At noon, Anna did not hold the key.',
    'At the same instant, Anna did not hold the brass key.',
    'At the same instant, John did not hold the key.',
    'At the same instant, Anna did not hold another key.',
    'At the same instant, Anna did not hold the key in her left hand.',
    'At the same instant, Anna might not hold the key.',
    'At the same instant, Anna handed over the key.',
    '“At the same instant, Anna did not hold the key.”',
    'In her dream, Anna did not hold the key.',
    'At the same instant, Anna did not hold the key, according to the warden.',
    'At the same instant, Anna did not hold the key?',
    'The clock struck one. ' + opposition,
  ]) {
    const { trace } = await analyzeManuscriptContinuity({ documentId: 'controls', scenes: [{ id: 's', text: claim + ' ' + second }] })
    assert.deepEqual(trace.admitted.statements, [], second)
    assert.equal(trace.findings.length, 0, second)
  }
  const split = await analyzeManuscriptContinuity({ documentId: 'viewpoints', scenes: [{ id: 'a', text: claim }, { id: 'b', text: opposition }] })
  assert.equal(split.trace.findings.length, 0)
})
