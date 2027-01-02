const override = process.env.NAPI_RS_NATIVE_LIBRARY_PATH
const suffix = {
  darwin: { x64: 'darwin-x64', arm64: 'darwin-arm64' },
  linux: { x64: 'linux-x64-gnu' },
  win32: { x64: 'win32-x64-msvc' },
}[process.platform]?.[process.arch]

if (!override && (!suffix || (process.platform === 'linux' &&
    !process.report.getReport().header.glibcVersionRuntime))) {
  throw new Error(`Narrative Lens has no native addon for ${process.platform}/${process.arch}`)
}

const nativeBinding = require(override || `./narrative-lens.${suffix}.node`)
const bindingTarget = override ? nativeBinding.__napiBindingTarget ?? 'native' : 'native'
if (!Object.prototype.hasOwnProperty.call(nativeBinding, '__napiBindingTarget')) {
  Object.defineProperty(nativeBinding, '__napiBindingTarget', { value: bindingTarget, enumerable: true })
}
const supersedable = ({ kind }) => kind === 2 || kind === 17 || kind === 18 || kind === 22

class ManuscriptSession {
  #worker
  #queue = []
  #running = false
  #bytes = 0
  #continuity
  #completionCache

  constructor({ hosted = false } = {}) {
    this.#worker = new nativeBinding.__ManuscriptSessionWorker(hosted)
  }

  #work(kind, expected, input, mutates = false, raw = false, texts, signal) {
    if (!Number.isInteger(expected) || expected < 0 || expected > 0xffffffff) {
      return Promise.reject(new RangeError('Revision must be an unsigned 32-bit integer'))
    }
    let payload
    try {
      payload = typeof input === 'string' ? input : JSON.stringify(input)
    } catch (error) {
      return Promise.reject(error)
    }
    if (typeof payload !== 'string') return Promise.reject(new TypeError('Invalid session input'))
    const bytes = Buffer.byteLength(payload) + (texts?.reduce((n, t) => n + Buffer.byteLength(t), 0) ?? 0)
    let count = this.#queue.length
    let charge = this.#bytes + bytes
    if (mutates) {
      for (const job of this.#queue) {
        if (!supersedable(job)) continue
        count--
        charge -= job.bytes
      }
    }
    if (count >= 64 || charge > 128 * 1024 * 1024) {
      return Promise.reject(new RangeError('Manuscript session queue exceeds its input limit'))
    }
    this.#bytes += bytes
    return new Promise((resolve, reject) => {
      this.#queue.push({ kind, expected, payload, texts, bytes, raw, resolve, reject, signal })
      if (mutates) {
        if (kind === 0 || kind === 6) this.#completionCache = undefined
        this.cancel()
      }
      if (this.#running) return
      this.#running = true
      queueMicrotask(() => this.#drain())
    })
  }

  async #drain() {
    while (this.#queue.length) {
      const job = this.#queue.shift()
      const onAbort = () => this.#worker.cancel()
      try {
        job.signal?.throwIfAborted()
        job.signal?.addEventListener('abort', onAbort, { once: true })
        const result = await this.#worker.work(job.kind, job.expected, job.payload, job.texts)
        job.resolve(job.raw ? result : JSON.parse(result))
      } catch (error) {
        job.reject(job.signal?.aborted ? job.signal.reason : error)
      } finally {
        job.signal?.removeEventListener('abort', onAbort)
        this.#bytes -= job.bytes
      }
    }
    this.#running = false
  }

  submit(manuscript) {
    try {
      const scenes = manuscript?.scenes
      if (Array.isArray(scenes) && scenes.length <= 10000 &&
          scenes.reduce((n, scene) => n + (typeof scene?.text === 'string' ? scene.text.length : 0), 0) >= 256 * 1024) {
        const texts = []
        const metadata = scenes.map(scene => {
          if (typeof scene?.text !== 'string') {
            throw new TypeError('Invalid manuscript scene text')
          }
          texts.push(scene.text)
          return { ...scene, text: '' }
        })
        return this.#work(0, 0, { ...manuscript, scenes: metadata }, true, false, texts)
      }
      return this.#work(0, 0, manuscript, true)
    } catch (error) {
      return Promise.reject(error)
    }
  }
  update(revision, edit) { return this.#work(1, revision, edit, true) }
  step(revision, request = {}) { return this.#work(2, revision, request) }
  setUpstream(revision, evidence) { return this.#work(3, revision, evidence, true) }
  patchUpstream(revision, patch) { return this.#work(23, revision, patch, true) }
  setNarrativeEvidence(revision, evidence) { return this.#work(15, revision, evidence, true) }
  narrativeSourceScenes(revision) { return this.#work(16, revision, null) }
  async #withContinuitySource(revision, provider, options, run, local = false) {
    const model = options?.model
    if (!local && (typeof provider !== 'function' || typeof model !== 'string' ||
        !model.trim() || model.length > 256)) throw new TypeError('Continuity requires a completion provider and a model ID')
    const modelRevision = options.modelRevision
    if (modelRevision !== undefined && (typeof modelRevision !== 'string' ||
        !modelRevision.trim() || modelRevision.length > 256)) throw new TypeError('Invalid continuity model revision')
    const external = options.signal
    if (external !== undefined && (typeof external?.aborted !== 'boolean' ||
        typeof external?.addEventListener !== 'function' || typeof external?.removeEventListener !== 'function')) {
      throw new TypeError('Continuity requires an AbortSignal for cancellation')
    }
    this.#continuity?.abort()
    const controller = new AbortController()
    this.#continuity = controller
    const { signal } = controller
    const forwardAbort = () => controller.abort(external.reason)
    try {
      if (external?.aborted) forwardAbort()
      else external?.addEventListener('abort', forwardAbort, { once: true })
      signal.throwIfAborted()
      const source = await this.#work(17, revision, null, false, false, undefined, signal)
      signal.throwIfAborted()
      if (local) return await run(source, signal)
      if (modelRevision === undefined) this.#completionCache = undefined
      else if (this.#completionCache?.provider !== provider || this.#completionCache?.model !== model ||
          this.#completionCache?.modelRevision !== modelRevision) {
        this.#completionCache = { provider, model, modelRevision, entries: new Map(), bytes: 0 }
      }
      return await run(source, signal, model, this.#completionCache)
    } finally {
      external?.removeEventListener('abort', forwardAbort)
      if (this.#continuity === controller) this.#continuity = undefined
    }
  }
  extractContinuityObservations(revision, provider, options) {
    const { extractObservations } = require('./semantic-projection.cjs')
    return this.#withContinuitySource(revision, provider, options, async (source, signal, model, cache) => {
      const observations = await extractObservations(source, provider, model, signal, cache)
      signal.throwIfAborted()
      return { revision, ...observations }
    })
  }
  continuityCandidates(revision, { signal } = {}) {
    const { retrieve } = require('./semantic-projection.cjs')
    return this.#withContinuitySource(revision, undefined, { signal }, (source, signal) => {
      const { trace } = retrieve(source, signal)
      return { revision, ...trace }
    }, true)
  }
  async analyzeContinuity(revision, provider, options) {
    const { project, projectObservations } = require('./semantic-projection.cjs')
    const { screen } = require('./semantic-screening.cjs')
    const pairs = options?.witnessPairs
    const strategy = options?.strategy ?? (provider === undefined ? 'graph' : 'paired')
    if (!['paired', 'observations', 'graph', 'screened'].includes(strategy)) throw new TypeError('Invalid continuity strategy')
    const threshold = options?.threshold
    if (threshold !== undefined && (strategy !== 'screened' || !Number.isFinite(threshold) || Math.abs(threshold) > 12)) {
      throw new TypeError('Invalid continuity threshold')
    }
    if (strategy === 'screened' && pairs !== undefined) throw new TypeError('Screened continuity does not accept witness pairs')
    if (pairs !== undefined && (!Array.isArray(pairs) || pairs.length > 128 ||
        pairs.some(p => !Number.isInteger(p?.a) || !Number.isInteger(p?.b) || p.a < 1 || p.a >= p.b || p.b > 8192))) {
      throw new TypeError('Invalid continuity witness locations')
    }
    const local = strategy === 'graph'
    if (local) {
      if (provider !== undefined) throw new TypeError('The graph strategy runs locally without a provider')
      options = { signal: options?.signal, witnessPairs: pairs }
    }
    return this.#withContinuitySource(revision, provider, options, async (source, signal, model, cache) => {
      const { evidence, trace, contexts } = strategy === 'screened'
        ? await screen(source, provider, model, signal, cache, threshold)
        : strategy === 'observations'
          ? await projectObservations(source, provider, model, signal, cache, pairs)
          : await project(source, provider, model, signal, pairs, cache, local)
      signal.throwIfAborted()
      const projected = await this.#work(18, revision, contexts?.length ? { evidence, contexts } : evidence,
        false, false, undefined, signal)
      signal.throwIfAborted()
      const current = projected.revision
      const solveStarted = performance.now()
      let analyzed
      for (let i = 0; i < 128; i += 1) {
        signal.throwIfAborted()
        analyzed = await this.#work(2, current, {}, false, false, undefined, signal)
        if (analyzed.priority === 'deep' || analyzed.assessment === 'superseded' ||
            analyzed.diagnostics?.some(d => d.code === 'retained_budget_exhausted')) break
      }
      signal.throwIfAborted()
      const [reported, report] = await this.currentReport()
      if (reported !== current) throw new DOMException('Manuscript revision has changed', 'AbortError')
      const solverMs = await this.#work(19, current, null)
      signal.throwIfAborted()
      const reading = report?.narrative
      trace.inferences = analyzed?.priority === 'deep' ? (reading?.inferences ?? []).filter(inference =>
        ['history_conflict', 'state_consistency', 'dependency'].includes(inference.kind) &&
        reading.observations[inference.anchor].id.startsWith('continuity/')) : []
      trace.findings = (report?.findings ?? []).filter(f => {
        if (f.ruleId !== 'NL-NARRATIVE-DEPENDENCY') return false
        const anchor = f.evidence.find(e => e.role === 'primary')
        return anchor && trace.inferences.some(i => {
          if (i.status !== 'contradicted' || i.explanation !== f.message) return false
          const source = reading.observations[i.anchor].source
          return source.sceneId === anchor.sceneId && source.range.byteStart === anchor.range.byteStart &&
            source.range.byteEnd === anchor.range.byteEnd
        })
      })
      if (trace.outcome === 'admitted') {
        trace.outcome = trace.findings.length ? 'finding_emitted' :
          analyzed?.priority !== 'deep' || reading?.reasoningLimited ? 'solver_incomplete' : 'reasoner_found_no_conflict'
      }
      trace.solverMs = solverMs
      trace.retainedStepMs = performance.now() - solveStarted
      trace.retainedBytes = analyzed?.retainedBytes ?? projected.retainedBytes
      trace.modelCacheBytes = cache?.bytes ?? 0
      return { revision: current, report, projectionDelta: projected, analysisDelta: analyzed, trace }
    }, local)
  }
  decisions(revision) { return this.#work(21, revision, null) }
  previewEdit(revision, edit, evidence) { return this.#work(22, revision, { edit, evidence }) }
  sceneObservations(revision, sceneId) { return this.#work(13, revision, JSON.stringify(sceneId)) }
  inputRequest(revision, sceneId) { return this.#work(25, revision, JSON.stringify(sceneId)) }
  sceneInputs(revision, sceneId) { return this.#work(24, revision, JSON.stringify(sceneId)) }
  sceneGraphEvidence(revision, sceneId) { return this.#work(20, revision, JSON.stringify(sceneId)) }
  readerThrough(revision, sceneId) { return this.#work(14, revision, JSON.stringify(sceneId)) }
  currentReportJson() { return this.#work(5, 0, null, false, true) }
  currentFindings() { return this.#work(4, 0, null) }
  currentReport() { return this.#work(5, 0, null) }
  clearCache() {
    return this.#work(6, 0, null, true).then(() => undefined)
  }
  compareCurrent(baseline) { return this.#work(7, 0, baseline) }
  editorialReview(revision, request = {}) { return this.#work(8, revision, request) }
  recordFeedback(revision, feedback) { return this.#work(9, revision, feedback) }
  feedbackSnapshot() { return this.#work(10, 0, null) }
  restoreFeedback(revision, snapshot) { return this.#work(11, revision, snapshot).then(() => undefined) }
  forgetFeedback(revision, sequence) { return this.#work(12, revision, sequence) }
  cancel() {
    this.#queue = this.#queue.filter(job => {
      if (!supersedable(job)) return true
      this.#bytes -= job.bytes
      if (job.kind === 2) job.resolve({ revision: job.expected, assessment: 'superseded' })
      else job.reject(new DOMException('The continuity analysis was superseded', 'AbortError'))
      return false
    })
    this.#worker.cancel()
    this.#continuity?.abort()
  }
}

async function analyzeManuscriptContinuity(manuscript, provider, options) {
  const session = new ManuscriptSession()
  return session.analyzeContinuity(await session.submit(manuscript), provider, options)
}

async function extractContinuityObservations(manuscript, provider, options) {
  const session = new ManuscriptSession()
  return session.extractContinuityObservations(await session.submit(manuscript), provider, options)
}

module.exports = Object.assign(nativeBinding, { ManuscriptSession, analyzeManuscriptContinuity, extractContinuityObservations })
