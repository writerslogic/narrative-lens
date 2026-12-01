import type { Configuration, Manuscript, Report, Scene } from './manuscript'
import type { AnalysisDelta, AnalysisRequest, EditorialRequest, EditorialReview, FeedbackInput, FeedbackSnapshot, Finding, ManuscriptEdit,
  NarrativeAnnotation, NarrativeFact, NarrativePremise, StoryInterval, NarrativeObservation, ReaderSignal, RecordedFeedback, RevisionComparison } from './manuscript.generated'

export type FactInput = Pick<NarrativeFact, 'role' | 'thread'> & Partial<Omit<NarrativeFact, 'role' | 'thread'>>
export type AnnotationInput = Pick<NarrativeAnnotation, 'id' | 'source'> & {
  fact: FactInput
  readerVisible?: boolean
  premises?: { relation: NarrativePremise['relation']; fact: FactInput }[]
  interval?: Omit<StoryInterval, 'perspective' | 'validThrough'> & Partial<Pick<StoryInterval, 'perspective' | 'validThrough'>>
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
  readability?: BluePencilReadability | null
}

export type UpstreamEvidence = UpstreamInput & (
  | { narrative?: object | null; narrativeUtf16?: never }
  | { narrative?: never; narrativeUtf16: object }
)

export type SupersededStep = { revision: number; assessment: 'superseded' }

export type FeedbackDecision = Omit<FeedbackInput, 'note'> & Partial<Pick<FeedbackInput, 'note'>>

export declare class ManuscriptSession {
  submit(manuscript: Manuscript | string): Promise<number>
  update(revision: number, edit: SessionEdit | string): Promise<AnalysisDelta>
  step(revision: number, request?: Partial<AnalysisRequest> | string): Promise<AnalysisDelta | SupersededStep>
  setUpstream(revision: number, evidence: UpstreamEvidence | string): Promise<AnalysisDelta>
  sceneObservations(revision: number, sceneId: string): Promise<NarrativeObservation[]>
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
