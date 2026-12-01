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
class ManuscriptSession {
  #worker = new nativeBinding.__ManuscriptSessionWorker()
  #queue = []
  #running = false
  #bytes = 0

  #work(kind, expected, input, mutates = false, raw = false, texts) {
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
    if (mutates) this.cancel()
    if (this.#queue.length >= 64 || this.#bytes + bytes > 128 * 1024 * 1024) {
      return Promise.reject(new RangeError('Manuscript session queue exceeds its input limit'))
    }
    this.#bytes += bytes
    return new Promise((resolve, reject) => {
      this.#queue.push({ kind, expected, payload, texts, bytes, raw, resolve, reject })
      if (this.#running) return
      this.#running = true
      queueMicrotask(() => this.#drain())
    })
  }

  async #drain() {
    while (this.#queue.length) {
      const job = this.#queue.shift()
      try {
        const result = await this.#worker.work(job.kind, job.expected, job.payload, job.texts)
        job.resolve(job.raw ? result : JSON.parse(result))
      } catch (error) {
        job.reject(error)
      } finally {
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
  sceneObservations(revision, sceneId) { return this.#work(13, revision, JSON.stringify(sceneId)) }
  readerThrough(revision, sceneId) { return this.#work(14, revision, JSON.stringify(sceneId)) }
  currentReportJson() { return this.#work(5, 0, null, false, true) }
  currentFindings() { return this.#work(4, 0, null) }
  currentReport() { return this.#work(5, 0, null) }
  clearCache() { return this.#work(6, 0, null, true).then(() => undefined) }
  compareCurrent(baseline) { return this.#work(7, 0, baseline) }
  editorialReview(revision, request = {}) { return this.#work(8, revision, request) }
  recordFeedback(revision, feedback) { return this.#work(9, revision, feedback) }
  feedbackSnapshot() { return this.#work(10, 0, null) }
  restoreFeedback(revision, snapshot) { return this.#work(11, revision, snapshot).then(() => undefined) }
  forgetFeedback(revision, sequence) { return this.#work(12, revision, sequence) }
  cancel() {
    this.#queue = this.#queue.filter(job => {
      if (job.kind !== 2) return true
      this.#bytes -= job.bytes
      job.resolve({ revision: job.expected, assessment: 'superseded' })
      return false
    })
    this.#worker.cancel()
  }
}

module.exports = Object.assign(nativeBinding, { ManuscriptSession })
