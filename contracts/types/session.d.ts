import type { Configuration, Manuscript, Report, Scene } from './manuscript'
import type { DecisionExplanation, RevisionPreview, AnalysisDelta, AnalysisRequest, EditorialRequest, EditorialReview, FeedbackInput, FeedbackSnapshot, Finding, ManuscriptEdit,
  NarrativeAnnotation, NarrativeDocumentEvidence, NarrativeFact, NarrativeInference, NarrativePremise, NarrativeSourceScene, NarrativeStatement, StatementSemantics, StoryInterval, NarrativeObservation, ReaderSignal, RecordedFeedback, RevisionComparison } from './manuscript.generated'

export type FactInput = Pick<NarrativeFact, 'role' | 'thread'> & Partial<Omit<NarrativeFact, 'role' | 'thread'>>
export type AnnotationInput = Pick<NarrativeAnnotation, 'id' | 'source'> & {
  fact: FactInput
  readerVisible?: boolean
  premises?: { relation: NarrativePremise['relation']; fact: FactInput }[]
  interval?: Omit<StoryInterval, 'perspective' | 'validThrough'> & Partial<Pick<StoryInterval, 'perspective' | 'validThrough'>>
}

export type DocumentEvidenceInput = Omit<NarrativeDocumentEvidence, 'statements'> & {
  statements: (Pick<NarrativeStatement, 'id' | 'span'> & Pick<AnnotationInput, 'fact' | 'premises' | 'interval'> & {
    trigger?: NarrativeStatement['trigger']
    semantics: Pick<StatementSemantics, 'scope'> & { replaces?: FactInput | null }
  })[]
}

export type SessionEdit =
  | Exclude<ManuscriptEdit, { kind: 'replace' | 'insert' | 'controls' | 'annotate' }>
  | { kind: 'annotate'; sceneId: string; textRevision: number; observations: AnnotationInput[] }
  | { kind: 'replace'; scene: Scene }
  | { kind: 'insert'; index: number; scene: Scene }
  | { kind: 'controls'; configuration: Configuration; knownCharacters: string[] }

export type BluePencilReadability = {
  flesch_reading_ease: number
  flesch_kincaid_grade: number
  gunning_fog: number
  coleman_liau: number
  automated_readability: number
  words: number
  sentences: number
}

interface UpstreamInput {
  sceneId: string
  textRevision: number
}

export type UpstreamEvidence = UpstreamInput & { readability?: BluePencilReadability | null } & (
  | { narrative?: object | null; narrativeUtf16?: never }
  | { narrative?: never; narrativeUtf16: object }
)

export interface EvidenceSource {
  /** Lowercase hexadecimal SHA-256 digest of the exact scene text that was read, as UTF-8. */
  sha256: string
  /** The engine, version and settings that produced the input. */
  method: string
  /** Ordered scene ranges the Graph reading did not cover, in the offset units of that evidence. */
  gaps?: { span: [start: number, end: number]; reason: 'boundary_context' | 'split_token' | 'section_budget' }[]
}

type MeasurementSource = Omit<EvidenceSource, 'gaps'> & { gaps?: [] }

/** Half-open UTF-8 byte offsets in the scene. */
type BluePencilSpan = { start: number; end: number }

interface BluePencilSelection {
  revision: number
  sequence: number
  language: string
}

/**
 * Pass `selectedMeasurements` and, when requested, `selectedGrammar` from the same BluePencil
 * revision and sequence. Use the selections from `inputRequest` on the full plain-text scene.
 * Lens requires words, sentences, paragraphs and Lens readability at runtime.
 */
export interface SceneMeasurements {
  measurements: BluePencilSelection & {
    schema: 1
    range: BluePencilSpan
    format: 'plain' | 'markdown' | 'fountain' | 'html' | 'latex'
    words?: readonly BluePencilSpan[]
    sentences?: readonly BluePencilSpan[]
    paragraphs?: readonly BluePencilSpan[]
    readability?: {
      method: 'lens' | 'blue_pencil'
      totals: { words: number; sentences: number; syllables: number; complex: number; letters: number }
      scores?: BluePencilReadability | null | undefined
    }
  }
  grammar?: (BluePencilSelection & {
    limited: boolean
    findings: readonly {
      kind: 'spelling' | 'repetition' | 'whitespace'
      span: BluePencilSpan
      message: string
      replacements: readonly string[]
    }[]
  }) | null
}

type NarrativePatch =
  | { narrative: object; narrativeUtf16?: never; narrativeSource?: EvidenceSource }
  | { narrative?: never; narrativeUtf16: object; narrativeSource?: EvidenceSource }
  | { narrative?: null; narrativeUtf16?: never; narrativeSource?: never }
  | { narrative?: never; narrativeUtf16: null; narrativeSource?: never }

type MeasurementPatch =
  | { measurements: SceneMeasurements; readability?: never; readabilitySource?: MeasurementSource }
  | { measurements?: never; readability: BluePencilReadability; readabilitySource?: MeasurementSource }
  | { measurements?: null; readability?: never; readabilitySource?: never }
  | { measurements?: never; readability: null; readabilitySource?: never }

/**
 * An omitted field keeps the scene's input, and `null` withdraws it. Hosted sessions require
 * a source for each supplied input. Graph gaps use UTF-8 bytes with `narrative` and UTF-16 code
 * units with `narrativeUtf16`. Both BluePencil formats use `readabilitySource` and cover the scene.
 */
export type UpstreamPatch = UpstreamInput & NarrativePatch & MeasurementPatch

/** Returned gaps always use UTF-8 bytes. Only hosted sessions report `missing`. */
export type SceneInput<Source extends EvidenceSource = EvidenceSource> =
  | { status: 'supplied'; source: Required<Source> | null }
  | { status: 'computed' | 'pending' | 'missing' | 'unused'; source: null }

export interface SceneInputs {
  revision: number
  textRevision: number
  evidenceRevision: number
  /** The last stage completed at this revision. */
  stage: AnalysisDelta['priority']
  /** Used by the global and deep stages. */
  narrative: SceneInput
  /** Used from the local stage on. */
  readability: SceneInput<MeasurementSource>
  grammar: SceneInput<MeasurementSource>
}

export interface InputRequest {
  textRevision: number
  narrativeSource: Required<EvidenceSource>
  readabilitySource: Required<MeasurementSource>
  measurements: { words: true; sentences: true; paragraphs: true; readability: 'lens' }
  grammar: {
    limit: number
    selection: { repetition: boolean; spelling: boolean; common_typos_only: boolean; whitespace: boolean; dictionary: string[] }
    /** Source-ordered words with UTF-8 byte spans and zero-based head indices. */
    parse?: { span: BluePencilSpan; upos: string; head: number | null; deprel: string; pron_type: string | null }[]
  } | null
}

export type SupersededStep = { revision: number; assessment: 'superseded' }

export type FeedbackDecision = Omit<FeedbackInput, 'note'> & Partial<Pick<FeedbackInput, 'note'>>

export interface ContinuityCompletionRequest {
  model: string
  temperature: number
  max_tokens: number
  /** Structured stages of the paired and observation strategies. */
  response_format?: { type: 'json_schema'; json_schema: { name: string; strict: boolean; schema: object } }
  /** Screened requests ask for the ranked alternatives of the first answer token. */
  logprobs?: true
  top_logprobs?: number
  messages: { role: 'system' | 'user'; content: string }[]
}

export type ContinuityProvider = (request: ContinuityCompletionRequest, options: { signal: AbortSignal }) => Promise<{
  choices: { finish_reason: string | null; message: { content: string | null }
    logprobs?: { content: { token: string; logprob: number; top_logprobs: { token: string; logprob: number }[] }[] } | null }[]
}>

export interface ContinuityOptions {
  model: string
  /** Immutable model and provider configuration identifier for reuse within a session. */
  modelRevision?: string
  signal?: AbortSignal
  strategy?: 'paired' | 'observations' | 'screened'
  /** Screened strategy only: minimum log10 odds that every pair check supports the contradiction. */
  threshold?: number
  /** Restrict diagnostic interpretation to these one-based source passage numbers. */
  witnessPairs?: { a: number; b: number }[]
}

export type GraphContinuityOptions = Pick<ContinuityOptions, 'signal' | 'witnessPairs'> & { strategy: 'graph' }

export interface ContinuityWitness {
  passage: number
  sceneId: string
  span: [number, number]
  quote: string
}

export interface ContinuityObservation {
  kind: string
  span: [number, number]
  quote: string
  actor: string | null
  predicate: string | null
  argument: string | null
}

export interface ContinuityEndpoint {
  source: ContinuityWitness
  subject: ContinuityWitness
  assignment: ContinuityWitness
  role: 'presence' | 'custody' | 'access' | 'other'
  authority: 'narration' | 'testimony' | 'belief' | 'conditional' | 'embedded' | 'unknown'
  effect: 'holds' | 'denies' | 'starts' | 'ends' | 'requires' | 'unknown'
  speaker: string | null
  actor: string
  value: string
  entities: string[]
  span: [number, number]
  stateCue?: ContinuityWitness
  placement?: string
  applicableTime?: ContinuityWitness | null
  unresolvedTime?: ContinuityWitness | null
  predicate?: ContinuityWitness
  meaningBasis?: 'explicit_mental_state' | 'graph_assertion'
  activityCue?: ContinuityWitness
  movement?: ContinuityGrounding['movement']
  locationReference?: ContinuityWitness
}

export interface ContinuityGrounding {
  source?: ContinuityWitness | null
  subject?: ContinuityWitness | null
  assignment?: ContinuityWitness | null
  speech?: ContinuityObservation | null
  targetClause?: ContinuityWitness
  expectedClause?: ContinuityWitness
  reference?: { kind: 'relative_clause'; pronoun: ContinuityWitness; antecedent: ContinuityWitness; activity: ContinuityWitness } |
    { kind: 'locative_reference'; expression: ContinuityWitness; antecedent: ContinuityWitness }
  movement?: { path: ContinuityWitness; boundary: ContinuityWitness | null; enclosure: ContinuityWitness | null;
    completion: ContinuityWitness | null; direction: 'origin' | 'destination' | null;
    modality: 'conditional' | 'embedded' | null; inferred?: true }
  reportedPassage?: number
  reportedAssignment?: ContinuityWitness
  frameFrom?: 'grammar'
  reason?: string
}

export interface ContinuityTrace {
  outcome: 'finding_emitted' | 'solver_incomplete' | 'reasoner_found_no_conflict' | 'invalid_model_output' |
    'no_eligible_pairs' | 'no_observations' | 'interpretation_failed' | 'unsupported_assumptions'
  passages: { sceneId: string; lane: string | null; chronology: string | null; span: [number, number]; text: string }[]
  observations: ContinuityObservation[]
  strategy?: 'screened'
  threshold?: number
  pairs: { a: number; b: number; outcome: string; domain?: 'presence' | 'custody' | 'access';
    screen?: number; contradiction?: number; exclusion?: number | null; compatibility?: number | null; score?: number | null
    refined?: true; contextPassage?: number
    kind?: 'presence' | 'custody' | 'access' | 'other' | null;
    retrievalBasis?: 'locative_reference' | 'physical_custody' | 'graph_reference';
    interpretations?: { a: ContinuityEndpoint | null; b: ContinuityEndpoint | null; raw: unknown;
      grounding: { a: ContinuityGrounding; b: ContinuityGrounding } }[]; links?: unknown[];
    assumptions?: unknown; alternatives?: string[]; admitted?: { statements: string[]; relations: string[] };
    context?: { kind: 'temporal_reference' | 'spatial_reference'; evidence: ContinuityWitness }[] }[]
  retrieval?: { windows: [number, number][]; exclusions: { a: number; b: number; last: number; reason: string }[];
    omittedExclusions: number }
  filters: Record<string, number>
  admitted: Omit<DocumentEvidenceInput, 'source'> & { contexts?: { relationId: string; span: [number, number] }[] }
  models: { stage: 'propose' | 'observe' | 'link' | 'observations' | 'clause_observations' | 'support' | 'movement_support' |
    'time_reference' | 'time_reference_choice' | 'screen' | 'partner' | 'pair' | 'kind' | 'context'
    ms: number; invalid: boolean; cacheHit?: true }[]
  stateReadings?: ContinuityObservationResult['readings']
  observationCoverage?: ContinuityObservationResult['coverage']
  clauseRecovery?: { clauses: ContinuityWitness[]; coverage: ContinuityObservationResult['coverage'] }
  omittedScenes: number
  omittedHints: number
  graphRuns: number
  graphMs: number
  sourceMs: number
  modelMs: number | null
  projectionMs: number
  solverMs: number | null
  retainedStepMs: number
  retainedBytes: number
  modelCacheBytes: number
  inferences: NarrativeInference[]
  findings: Finding[]
}

export interface ContinuityResult {
  revision: number
  report: Report | null
  projectionDelta: AnalysisDelta
  analysisDelta: AnalysisDelta | SupersededStep
  trace: ContinuityTrace
}

export interface ContinuityObservationResult {
  revision: number
  source: NarrativeDocumentEvidence['source']
  passages: ContinuityTrace['passages']
  graphObservations: ContinuityObservation[]
  readings: {
    state: ContinuityEndpoint | null
    grounding: ContinuityGrounding
    predicate: ContinuityWitness | null
    raw: unknown
    verification: unknown
    timeCue: ContinuityWitness | null
    applicableTime: ContinuityWitness | null
    status: 'supported' | 'unresolved_provenance' | 'unresolved_relationship' | 'unresolved_meaning' | 'unresolved_authority'
  }[]
  coverage: { analyzedPassages: number; omittedPassages: number; limitedObservations: boolean;
    omittedScenes: number; omittedHints: number }
  models: { stage: 'observations' | 'clause_observations' | 'support' | 'movement_support';
    ms: number; invalid: boolean; cacheHit?: true }[]
  filters: Record<string, number>
  graphRuns: number
  graphMs: number
  sourceMs: number
  modelMs: number | null
  modelCacheBytes: number
  projectionMs: number
}

type ByteSpan = [start: number, end: number]

export interface SceneGraphEvidence {
  textRevision: number
  evidenceRevision: number
  propositions: {
    kind: string
    rule: string
    span: ByteSpan
    predicate: ByteSpan
    arguments: { role: string; span: ByteSpan; entity: string | null }[]
    polarity: string
    factuality: string
    modality: string
    speaker: string | null
    listener: string | null
    utterance: ByteSpan | null
  }[]
  propositionLinks: { kind: string; from: ByteSpan; to: ByteSpan; cue: ByteSpan }[]
}

export declare class ManuscriptSession {
  /**
   * The caller of a hosted session supplies every Narrative Graph reading and BluePencil
   * measurement with `patchUpstream`. The session reports missing inputs and never reads them.
   */
  constructor(options?: { hosted?: boolean })
  submit(manuscript: Manuscript | string): Promise<number>
  update(revision: number, edit: SessionEdit | string): Promise<AnalysisDelta>
  step(revision: number, request?: Partial<AnalysisRequest> | string): Promise<AnalysisDelta | SupersededStep>
  setUpstream(revision: number, evidence: UpstreamEvidence | string): Promise<AnalysisDelta>
  patchUpstream(revision: number, patch: UpstreamPatch | string): Promise<AnalysisDelta>
  setNarrativeEvidence(revision: number, evidence: DocumentEvidenceInput | NarrativeDocumentEvidence | null | string): Promise<AnalysisDelta>
  narrativeSourceScenes(revision: number): Promise<(NarrativeSourceScene & { textRevision: number })[]>
  continuityCandidates(revision: number, options?: { signal?: AbortSignal }): Promise<Pick<ContinuityTrace,
    'observations' | 'passages' | 'filters' | 'omittedScenes' | 'omittedHints' | 'graphRuns' | 'graphMs' | 'sourceMs'> & {
      revision: number; retrieval: NonNullable<ContinuityTrace['retrieval']>
      pairs: Omit<ContinuityTrace['pairs'][number], 'outcome'>[]
    }>
  analyzeContinuity(revision: number, provider?: undefined,
    options?: GraphContinuityOptions): Promise<ContinuityResult>
  analyzeContinuity(revision: number, provider: ContinuityProvider, options: ContinuityOptions): Promise<ContinuityResult>
  extractContinuityObservations(revision: number, provider: ContinuityProvider,
    options: Pick<ContinuityOptions, 'model' | 'modelRevision' | 'signal'>): Promise<ContinuityObservationResult>
  decisions(revision: number): Promise<DecisionExplanation[]>
  previewEdit(revision: number, edit: Extract<SessionEdit, { kind: 'remove' | 'move' }>, evidence?: DocumentEvidenceInput | NarrativeDocumentEvidence): Promise<RevisionPreview>
  sceneObservations(revision: number, sceneId: string): Promise<NarrativeObservation[]>
  inputRequest(revision: number, sceneId: string): Promise<InputRequest>
  sceneInputs(revision: number, sceneId: string): Promise<SceneInputs>
  sceneGraphEvidence(revision: number, sceneId: string): Promise<SceneGraphEvidence | null>
  readerThrough(revision: number, sceneId: string): Promise<ReaderSignal[]>
  currentReportJson(): Promise<string>
  currentFindings(): Promise<[revision: number, findings: Finding[]]>
  currentReport(): Promise<[revision: number, report: Report | null]>
  compareCurrent(baseline: Report | string): Promise<[revision: number, comparison: RevisionComparison]>
  clearCache(): Promise<void>
  editorialReview(revision: number, request?: Partial<EditorialRequest> | string): Promise<EditorialReview>
  recordFeedback(revision: number, feedback: FeedbackDecision | string): Promise<RecordedFeedback>
  feedbackSnapshot(): Promise<FeedbackSnapshot>
  restoreFeedback(revision: number, snapshot: FeedbackSnapshot | string): Promise<void>
  forgetFeedback(revision: number, sequence: number): Promise<boolean>
  cancel(): void
}

export declare function analyzeManuscriptContinuity(manuscript: Manuscript, provider?: undefined,
  options?: GraphContinuityOptions): Promise<ContinuityResult>
export declare function analyzeManuscriptContinuity(manuscript: Manuscript, provider: ContinuityProvider,
  options: ContinuityOptions): Promise<ContinuityResult>

export declare function extractContinuityObservations(manuscript: Manuscript, provider: ContinuityProvider,
  options: Pick<ContinuityOptions, 'model' | 'modelRevision' | 'signal'>): Promise<ContinuityObservationResult>
