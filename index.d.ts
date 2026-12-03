export declare const __napiBindingTarget: 'native' | 'wasm32-wasi' | 'wasm32-wasip1'
export { ManuscriptSession } from './contracts/types/session'
export type { ContinuityEndpoint, ContinuityGrounding, ContinuityObservation, ContinuityObservationResult, ContinuityOptions, ContinuityProvider,
  ContinuityResult, ContinuityTrace, ContinuityWitness } from './contracts/types/session'

export declare class __ManuscriptSessionWorker {
  constructor()
}
export type SessionWorker = __ManuscriptSessionWorker

export declare class ManuscriptContext {
  constructor(maxCacheBytes?: number | undefined | null)
  analyze(manuscript: import('./contracts/types/manuscript').Manuscript): import('./contracts/types/manuscript').Report
  analyzeAsync(manuscript: import('./contracts/types/manuscript').Manuscript): Promise<import('./contracts/types/manuscript').Report>
  stats(): import('./contracts/types/manuscript').CacheStats
  clear(): void
}

/**
 * Aggregate pacing metrics across all scenes. Returns `null` when
 * `scene_metrics` is empty.
 */
export declare function aggregatePacing(sceneMetrics: Array<PacingMetricsInput>): import('./contracts/types/standalone.generated').AggregatePacingResult

export declare function analyzeAuthorCausality(manuscript: import('./contracts/types/manuscript').Manuscript, nodes: import('./contracts/types/standalone.generated').AuthorCausalNode[], interventions: import('./contracts/types/standalone.generated').AuthorIntervention[]): import('./contracts/types/standalone.generated').AnalyzeAuthorCausalityResult

export declare function analyzeAuthorEpistemics(manuscript: import('./contracts/types/manuscript').Manuscript, propositions: import('./contracts/types/standalone.generated').AuthorProposition[], events: import('./contracts/types/standalone.generated').AuthorKnowledgeEvent[], queries: import('./contracts/types/standalone.generated').AuthorEpistemicQuery[]): import('./contracts/types/standalone.generated').AnalyzeAuthorEpistemicsResult

export declare function analyzeAuthorKnowledge(manuscript: import('./contracts/types/manuscript').Manuscript, propositions: import('./contracts/types/standalone.generated').AuthorProposition[], events: import('./contracts/types/standalone.generated').AuthorKnowledgeEvent[]): import('./contracts/types/standalone.generated').AnalyzeAuthorKnowledgeResult

/** Build lexical association candidates; causal mechanisms require author input. */
export declare function analyzeCausality(scenes: Array<string>, characters: Array<string>): import('./contracts/types/standalone.generated').AnalyzeCausalityResult

/** Build voice profiles for every character and flag same-sounding pairs. */
export declare function analyzeCharacterVoices(characterNames: Array<string>, characterDialogueLines: Array<Array<string>>): import('./contracts/types/standalone.generated').AnalyzeCharacterVoicesResult

/** Analyze dialogue patterns across all extracted dialogue lines. */
export declare function analyzeDialoguePatterns(allDialogue: Array<DialogueLineInput>, knownCharacters: Array<string>): import('./contracts/types/standalone.generated').AnalyzeDialoguePatternsResult

/** Measure dialogue stylometry and located lexical cues, with sample coverage. */
export declare function analyzeDialogueRealism(turnScenes: Array<number>, turnSpeakers: Array<string>, turnTexts: Array<string>, characters: Array<string>): import('./contracts/types/standalone.generated').AnalyzeDialogueRealismResult

/** Analyze foreshadowing setup-payoff arcs across scenes. */
export declare function analyzeForeshadowing(scenesTokens: Array<Array<string>>, totalScenes: number): import('./contracts/types/standalone.generated').AnalyzeForeshadowingResult

/**
 * Analyze narrative gaps based on signals from other analysis modules: broken
 * promises `(description, promiseScene)`, consequenceless decisions
 * `(character, scene)`, pacing stall zones `(startScene, endScene)`, and
 * unresolved ironies `(description, scene)`.
 */
export declare function analyzeGaps(brokenPromises: Array<[string, number]>, consequencelessDecisions: Array<[string, number]>, stallZones: Array<[number, number]>, unresolvedIronies: Array<[string, number]>, totalScenes: number, climaxScene: number): import('./contracts/types/standalone.generated').AnalyzeGapsResult

export declare function analyzeHistoricalCatalogue(manuscript: import('./contracts/types/manuscript').Manuscript, catalogue: import('./contracts/types/standalone.generated').HistoricalEntry[], usages: import('./contracts/types/standalone.generated').HistoricalUsage[], targetYear: number, toleranceYears: number): import('./contracts/types/standalone.generated').AnalyzeHistoricalCatalogueResult

export declare function analyzeManuscript(manuscript: import('./contracts/types/manuscript').Manuscript): import('./contracts/types/manuscript').Report

export declare function analyzeManuscriptAsync(manuscript: import('./contracts/types/manuscript').Manuscript): Promise<import('./contracts/types/manuscript').Report>

export declare function analyzeManuscriptContinuity(
  manuscript: import('./contracts/types/manuscript').Manuscript,
  provider: import('./contracts/types/session').ContinuityProvider,
  options: import('./contracts/types/session').ContinuityOptions,
): Promise<import('./contracts/types/session').ContinuityResult>

export declare function extractContinuityObservations(
  manuscript: import('./contracts/types/manuscript').Manuscript,
  provider: import('./contracts/types/session').ContinuityProvider,
  options: Pick<import('./contracts/types/session').ContinuityOptions, 'model' | 'modelRevision' | 'signal'>,
): Promise<import('./contracts/types/session').ContinuityObservationResult>

/** Analyze the opening pages of a manuscript for hook strength and agent appeal. */
export declare function analyzeOpening(text: string, genre: string, fullManuscriptVoiceFingerprint?: Array<number> | undefined | null): import('./contracts/types/standalone.generated').AnalyzeOpeningResult

export declare function analyzeOpeningChecked(text: string, genre: string, baseline?: import('./contracts/types/standalone.generated').CharacterVoiceProfile): import('./contracts/types/standalone.generated').AnalyzeOpeningResult

/** Analyze a single scene and return its pacing metrics. */
export declare function analyzePacing(sceneId: number, dialogueTokens: number, totalTokens: number, sentencesCount: number): import('./contracts/types/standalone.generated').AnalyzePacingResult

export declare function analyzePromiseEvents(manuscript: import('./contracts/types/manuscript').Manuscript, events: import('./contracts/types/standalone.generated').AuthorPromiseEvent[]): import('./contracts/types/standalone.generated').AnalyzePromiseEventsResult

/** Analyze how detected themes evolve and resolve across the manuscript. */
export declare function analyzeResolution(sceneThemes: Array<Record<string, number>>): import('./contracts/types/standalone.generated').AnalyzeResolutionResult

/**
 * Analyze a scene's tokens for anachronistic words given a target historical year.
 * Returns empty if target_year is 0 (no target set).
 */
export declare function analyzeScene(tokens: Array<string>, targetYear: number, sceneId: number): import('./contracts/types/standalone.generated').AnalyzeSceneResult

export declare function analyzeSceneChecked(tokens: Array<string>, targetYear: number, sceneId: number): import('./contracts/types/standalone.generated').AnalyzeSceneCheckedResult

/**
 * Analyze information density of a scene's text. `seen_nouns` carries nouns
 * seen in prior scenes across calls (JS has no mutable-reference channel, so
 * the updated set is returned alongside the density result instead of
 * mutated in place).
 */
export declare function analyzeSceneInfoDensity(sceneText: string, seenNouns: Array<string>): { entityDensity: number; actionDensity: number; nounDensity: number; newNounCount: number; totalNounCount: number; seenNouns: Array<string> }

export declare function analyzeSmog(text: string): import('./contracts/types/standalone.generated').AnalyzeSmogResult

/**
 * Analyze subtext across scenes (currently a reserved-for-reasoner stub:
 * always returns empty instances with zero density).
 */
export declare function analyzeSubtext(scenes: Array<string>, dialogueSegmentScenes: Array<number>, dialogueSegmentSpeakers: Array<string>, dialogueSegmentQuotes: Array<string>, dialogueSegmentContexts: Array<string>, emotionalStateCharacters: Array<string>, emotionalStateScenes: Array<number>, emotionalStateEmotions: Array<string>, genre: string): import('./contracts/types/standalone.generated').AnalyzeSubtextResult

export declare function analyzeSubtextAnnotations(manuscript: import('./contracts/types/manuscript').Manuscript, annotations: import('./contracts/types/standalone.generated').AuthorSubtextAnnotation[]): import('./contracts/types/standalone.generated').AnalyzeSubtextAnnotationsResult

/** Analyze syntax tension in scene text using the fallback (regex-only) path. */
export declare function analyzeSyntaxTension(sceneText: string): import('./contracts/types/standalone.generated').AnalyzeSyntaxTensionResult

export declare function analyzeThematicAnnotations(manuscript: import('./contracts/types/manuscript').Manuscript, theses: import('./contracts/types/standalone.generated').AuthorThematicThesis[], annotations: import('./contracts/types/standalone.generated').AuthorThematicAnnotation[]): import('./contracts/types/standalone.generated').AnalyzeThematicAnnotationsResult

export declare function buildAuthorMentalModel(manuscript: import('./contracts/types/manuscript').Manuscript, propositions: import('./contracts/types/standalone.generated').AuthorProposition[], events: import('./contracts/types/standalone.generated').AuthorKnowledgeEvent[]): import('./contracts/types/standalone.generated').BuildAuthorMentalModelResult

/**
 * Scan multiple scenes to infer a gender ("male"/"female"/"unknown") for each
 * named character. A gendered honorific ("Mrs.", "Sir") or a listed given name
 * decides without textual evidence; otherwise pronoun proximity decides, and
 * characters with too few nearby pronouns stay "unknown". Never emits "neutral".
 */
export declare function buildCharacterGenderMap(scenes: Array<string>, characters: Array<string>): Record<string, string>

/**
 * Build the reader's evolving mental model (belief trajectory, dramatic
 * ironies, revelations/twists) across scenes.
 */
export declare function buildMentalModel(scenes: Array<string>, characters: Array<string>, povCharacters: Array<string>, themeKeywords: Array<string>): import('./contracts/types/standalone.generated').BuildMentalModelResult

/** Build the promise-payoff ledger from analysis data. */
export declare function buildPromisePayoffLedger(scenes: Array<string>, sceneWordCounts: Array<number>, genre: string, foreshadowingItems: Array<[string, number, boolean]>, characterFirstAppearances: Array<[string, number]>, structureTemplate: string, totalScenes: number): import('./contracts/types/standalone.generated').BuildPromisePayoffLedgerResult

/**
 * Build the timeline projection: the given `(documentId, text)` documents, in
 * the order supplied, each tagged with its first detected time hint.
 */
export declare function buildTimeline(documents: Array<[string, string]>, overrides?: import('./contracts/types/standalone.generated').TimelineOverride[]): import('./contracts/types/standalone.generated').BuildTimelineResult

/** Build a character's voice profile from their dialogue lines. */
export declare function buildVoiceProfile(characterName: string, dialogueLines: Array<string>): import('./contracts/types/standalone.generated').BuildVoiceProfileResult

export declare function buildVoiceProfileChecked(characterName: string, dialogueLines: Array<string>): import('./contracts/types/standalone.generated').BuildVoiceProfileCheckedResult

export interface CharacterVoiceProfileInput {
  character: string
  avgSentenceLength: number
  vocabularyRichness: number
  questionRate: number
  exclamationRate: number
  contractionRate: number
  formalityScore: number
  avgWordLength: number
  uniquePhrases: Array<string>
  topWords: Array<string>
}

/** Check a manuscript's compliance with genre conventions. */
export declare function checkGenreCompliance(genre: string, hasHea: boolean, hasSolution: boolean, hasTickingClock: boolean, protagonistSurvives: boolean, characterGrowth: boolean, worldbuildingPresent: boolean, wordCount: number, structureHealth: number, tensionArcShape: string): import('./contracts/types/standalone.generated').CheckGenreComplianceResult

export declare function checkGenreComplianceChecked(genre: string, evidence: Partial<import('./contracts/types/standalone.generated').GenreEvidence>): import('./contracts/types/standalone.generated').CheckGenreComplianceResult

/**
 * Run the built-in grammar checks (duplicated words, stray whitespace,
 * sentence-start capitalization) over `text`.
 */
export declare function checkGrammar(text: string): Array<GrammarFindingJs>

/**
 * Collect prose quality issues from scenes: overlong sentences, passive
 * voice, adverb clusters, repetitive openers, cliches, floating-head
 * dialogue, filter words, monotonous rhythm, and purple prose.
 */
export declare function collectProseExamples(scenes: Array<string>): import('./contracts/types/standalone.generated').CollectProseExamplesResult

export declare function compareManuscriptReports(before: import('./contracts/types/manuscript').Report, after: import('./contracts/types/manuscript').Report): import('./contracts/types/manuscript').RevisionComparison

/**
 * Pairwise-compare voice profiles and flag characters whose voices are too
 * similar.
 */
export declare function compareVoices(profiles: Array<CharacterVoiceProfileInput>): import('./contracts/types/standalone.generated').CompareVoicesResult

/**
 * Compute confidence for a specific finding based on signal agreement and
 * scene confidence.
 */
export declare function computeFindingConfidence(signalCount: number, totalSignals: number, sceneConfidence: number): number

/** Compute narrative entropy (information-pacing) across the manuscript. */
export declare function computeNarrativeEntropy(scenes: Array<string>, themes: Array<[string, number]>, structureTemplate: string, genre: string, characterArcs: Array<[string, string]>): import('./contracts/types/standalone.generated').ComputeNarrativeEntropyResult

/**
 * Compute readability metrics (FKGL, Gunning Fog, SMOG, ARI, Coleman-Liau,
 * Flesch ease, Dale-Chall) for `text`.
 */
export declare function computeReadability(text: string): ReadabilityResultJs

/** Compute confidence for readability metrics based on sample size. */
export declare function computeReadabilityConfidence(wordCount: number, sentenceCount: number): import('./contracts/types/standalone.generated').ComputeReadabilityConfidenceResult

/** Compute confidence for analysis of a scene based on its text content. */
export declare function computeSceneConfidence(sceneText: string, sceneId: number): import('./contracts/types/standalone.generated').ComputeSceneConfidenceResult

export declare function defaultManuscriptConfiguration(): import('./contracts/types/manuscript').ResolvedConfiguration

/**
 * Detect genre using SBERT cosine similarity against genre descriptions when the
 * model is available, degrading to the keyword/prose-stats heuristic otherwise.
 */
export declare function detectGenre(themes: Array<string>, tensionPattern: Array<number>, dialogueRatio: number, fkgl: number): import('./contracts/types/standalone.generated').DetectGenreResult

/**
 * Detect genre from a raw manuscript sample using SBERT cosine similarity when
 * available, falling back to the label/theme-driven `detectGenre` otherwise.
 */
export declare function detectGenreSmart(sampleText: string, themes: Array<string>, tensionPattern: Array<number>, dialogueRatio: number, fkgl: number): import('./contracts/types/standalone.generated').DetectGenreSmartResult

/** Detect themes using SBERT if available, falling back to keyword detection. */
export declare function detectThemesSmart(scenes: Array<string>, scenesTokens: Array<Array<string>>): import('./contracts/types/standalone.generated').DetectThemesSmartResult

export interface DialogueLineInput {
  sceneId: number
  quote: string
  speaker: string
  confidence: number
  method: string
  tagVerb?: string
}

/** Evaluate manuscript metrics against a genre's expected quantitative profile. */
export declare function evaluateAgainstGenre(genreLabel: string, fkgl: number, velocity: number, dialogueRatio: number, tensionVariance: number, tonalWhiplashCount: number, wordCount: number): import('./contracts/types/standalone.generated').EvaluateAgainstGenreResult

/** Explain a pacing issue (long sentences, or a talking-head scene) for one scene. */
export declare function explainPacing(velocity: number, sceneId: number, isTalkingHead: boolean, dialogueRatio: number): import('./contracts/types/standalone.generated').ExplainPacingResult

/**
 * Explain a readability score against a genre's target grade-level range, if
 * it falls outside that range.
 */
export declare function explainReadability(fkgl: number, targetMin: number, targetMax: number, genre: string): import('./contracts/types/standalone.generated').ExplainReadabilityResult

/**
 * Explain a show-don't-tell issue (`narrative_distance`, `filter_word`,
 * `diluted_action`, or any other issue type) found in `snippet`.
 */
export declare function explainShowDontTell(issueType: string, snippet: string): import('./contracts/types/standalone.generated').ExplainShowDontTellResult

/**
 * Explain a tension issue: a flat run, a sharp drop, or a manuscript with no
 * significant tension peak.
 */
export declare function explainTension(tension: number, prevTension: number, sceneId: number, flatCount: number, flatStart: number, totalScenes: number, maxTension: number): import('./contracts/types/standalone.generated').ExplainTensionResult

/** Explain a tonal shift between two scenes, if `from_tone` and `to_tone` differ. */
export declare function explainToneShift(fromTone: string, toTone: string, sceneId: number, genre: string): import('./contracts/types/standalone.generated').ExplainToneShiftResult

/**
 * Explain a "white room" issue: a scene with too little sensory grounding
 * for its length.
 */
export declare function explainWhiteRoom(sceneId: number, sensoryCount: number, wordCount: number): import('./contracts/types/standalone.generated').ExplainWhiteRoomResult

/** Extract dialogue from a scene and attribute each quote to a speaker. */
export declare function extractDialogue(sceneText: string, sceneId: number, knownCharacters: Array<string>): import('./contracts/types/standalone.generated').ExtractDialogueResult

export declare function extractDialogueChecked(sceneText: string, sceneId: number, knownCharacters: string[], options?: Partial<import('./contracts/types/standalone.generated').DialogueExtractionOptions>): import('./contracts/types/standalone.generated').ExtractDialogueCheckedResult

export declare function extractNamedEntities(texts: Array<string>): import('./contracts/types/standalone.generated').ExtractNamedEntitiesResult

export declare function extractPersons(scenes: Array<string>): import('./contracts/types/standalone.generated').ExtractPersonsResult

/** Map a writer-declared genre label to a canonical genre, if recognized. */
export declare function genreFromLabel(label: string): import('./contracts/types/standalone.generated').GenreFromLabelResult

/** Get the expected quantitative profile for a genre, by label. */
export declare function getGenreProfile(genreLabel: string): import('./contracts/types/standalone.generated').GetGenreProfileResult

/** Look up a built-in narrative structure template by name. */
export declare function getStructureTemplate(name: string): import('./contracts/types/standalone.generated').GetStructureTemplateResult

/** Compute aggregate tension metrics from per-scene suspense scores. */
export declare function getTensionMetrics(sceneScores: Array<number>): import('./contracts/types/standalone.generated').GetTensionMetricsResult

export interface GradeLevelsJs {
  fkgl: string
  gunningFog: string
  ari: string
  colemanLiau: string
  fleschEase: string
  daleChall: string
}

export interface GrammarFindingJs {
  kind: string
  utf16Start: number
  utf16End: number
  message: string
  replacements: Array<string>
}

export declare function listManuscriptRules(): Array<import('./contracts/types/manuscript').RuleDefinition>

/**
 * List the names of the built-in narrative structure templates
 * (three_act, heros_journey, save_the_cat, kishotenketsu, nonlinear).
 */
export declare function listStructureTemplates(): Array<string>

export declare function loadVerifiedModel(kind: import('./contracts/types/manuscript.generated').ModelKind, modelRoot: string, manifest: import('./contracts/types/manuscript.generated').ModelManifest): Promise<import('./contracts/types/manuscript.generated').ModelIdentity>

export declare function measureFindingConfidence(signalCount: number, totalSignals: number, sceneConfidence: number): import('./contracts/types/standalone.generated').MeasureFindingConfidenceResult

export declare function measureNarrativeUncertainty(manuscript: import('./contracts/types/manuscript').Manuscript, observations: import('./contracts/types/standalone.generated').SuppliedUncertainty[]): import('./contracts/types/standalone.generated').MeasureNarrativeUncertaintyResult

export declare function measureSemanticNovelty(embeddings: number[][], options?: Partial<import('./contracts/types/standalone.generated').SemanticNoveltyOptions>): import('./contracts/types/standalone.generated').MeasureSemanticNoveltyResult

/**
 * Measure how far a `current` (revised) voice profile has drifted from a
 * `baseline` (established) profile across the features both expose.
 */
export declare function measureVoiceDrift(baseline: CharacterVoiceProfileInput, current: CharacterVoiceProfileInput): import('./contracts/types/standalone.generated').MeasureVoiceDriftResult

/**
 * Convenience: build both profiles from baseline-text and current-text
 * lines (same speaker/narrator label) and measure drift between them.
 */
export declare function measureVoiceDriftFromText(label: string, baselineLines: Array<string>, currentLines: Array<string>): import('./contracts/types/standalone.generated').MeasureVoiceDriftFromTextResult

export interface PacingMetricsInput {
  sceneId: number
  dialogueRatio: number
  isTalkingHead: boolean
  velocity: number
  wordCount: number
  entityDensity: number
  nounDensity: number
  informationNovelty: number
  actionDensity: number
}

export declare function parseManuscriptReport(value: unknown): import('./contracts/types/manuscript').Report

export interface ReadabilityResultJs {
  fkgl: number
  gunningFog: number
  smog: number
  smogAvailable: boolean
  ari: number
  colemanLiau: number
  fleschEase: number
  daleChall: number
  sentenceCount: number
  wordCount: number
  syllableCount: number
  charCount: number
  polysyllableCount: number
  gradeLevels: GradeLevelsJs
  readabilityVariance: number
}

/**
 * Combine ranked id lists (best first) with reciprocal rank fusion. Returns
 * the fused ranking, strongest first, truncated to `limit`, as
 * `[id, score]` pairs.
 */
export declare function reciprocalRankFusion(rankings: Array<Array<string>>, k: number, limit: number): Array<[string, number]>

export declare function resolveAuthorCoreference(manuscript: import('./contracts/types/manuscript').Manuscript, links: import('./contracts/types/standalone.generated').AuthorCoreferenceLink[]): import('./contracts/types/standalone.generated').ResolveAuthorCoreferenceResult

/**
 * Resolve pronoun references to character names within a scene. `gender_map`
 * (character name -> "male"/"female"/"neutral"/"unknown") is inferred from
 * `scene_text` alone when omitted; they/them binds only to a character hinted
 * "neutral". Cast entries that prefix one another ("Hester", "Hester Prynne")
 * form one alias group, and `resolvedTo` names the entry the antecedent
 * literally matched. Narrative pronoun chains continue across quoted dialogue.
 */
export declare function resolveCoreferences(sceneText: string, knownCharacters: Array<string>, genderMap?: Record<string, string> | undefined | null): import('./contracts/types/standalone.generated').ResolveCoreferencesResult

/**
 * Resolve name mentions (surface, context-embedding pairs) into canonical
 * entities of the given `kind` ("character", "setting", "symbol", or "other").
 */
export declare function resolveEntities(mentions: Array<[string, Array<number>]>, kind: string): import('./contracts/types/standalone.generated').ResolveEntitiesResult

/**
 * Resolve mentions, then apply the writer's persisted corrections (each a JSON
 * object shaped like `EntityCorrection`, e.g. `{"surface": "...", "action":
 * {"kind": "assign", "canonical": "..."}}` or `{"kind": "reject"}`) over the
 * automatic result.
 */
export declare function resolveEntitiesWithCorrections(mentions: Array<[string, Array<number>]>, kind: string, corrections: Array<{ surface: string; action: { kind: 'assign'; canonical: string } | { kind: 'reject' } }>): import('./contracts/types/standalone.generated').ResolveEntitiesWithCorrectionsResult

/** Suggest the best-fitting structure template for a set of scene tensions/purposes. */
export declare function suggestBestTemplate(sceneTensions: Array<number>, scenePurposes: Array<string>): string

/**
 * Track per-character and reader epistemic states across scenes, computing
 * asymmetries, revelations, and the suspense curve.
 */
export declare function trackEpistemics(scenes: Array<string>, characters: Array<string>, povCharacters: Array<string>): import('./contracts/types/standalone.generated').TrackEpistemicsResult

/** Track the thematic argument across the manuscript. */
export declare function trackThematicArgument(scenes: Array<string>, themes: Array<[string, number]>, characters: Array<string>, characterDecisions: Array<[string, number, string]>, genre: string): import('./contracts/types/standalone.generated').TrackThematicArgumentResult

/**
 * Analyze scenes and characters to produce a full world state analysis
 * (facts, continuity violations, character knowledge, information flow).
 */
export declare function trackWorldState(scenes: Array<string>, characters: Array<string>): import('./contracts/types/standalone.generated').TrackWorldStateResult

export declare function trackWorldStateCurrent(scenes: string[], characters: string[], options?: Partial<import('./contracts/types/standalone.generated').WorldStateOptions>): import('./contracts/types/standalone.generated').TrackWorldStateCurrentResult

/**
 * Train a corpus embedding from `texts` (default build options) and return
 * the `k` vocabulary words most similar to `word`, strongest first.
 *
 * Combined rather than exposing `CorpusEmbedding` as a stateful object: napi
 * cannot cheaply hold a live Rust struct across separate calls without
 * `#[napi]` on the struct itself (a bigger design decision than this binding
 * pass), so training and querying are fused into one call instead.
 */
export declare function trainAndFindNearest(texts: Array<string>, word: string, k: number): Array<[string, number]>

/**
 * Train a corpus embedding from `texts` (default build options) and return
 * the cosine similarity between `word_a` and `word_b` in that space.
 *
 * Same fused-call design as `trainAndFindNearest`, avoiding a stateful
 * `CorpusEmbedding` handle across the FFI boundary.
 */
export declare function trainAndSimilarity(texts: Array<string>, wordA: string, wordB: string): number

/** Score how well a set of scene tensions/purposes matches a structure template. */
export declare function validateStructure(templateName: string, sceneTensions: Array<number>, scenePurposes: Array<string>): import('./contracts/types/standalone.generated').ValidateStructureResult

/**
 * Rank the most-frequent content words in `text`, most-frequent first,
 * keeping at most `limit`, using the crate's built-in stopword set.
 */
export declare function wordFrequencies(text: string, limit: number): import('./contracts/types/standalone.generated').WordFrequenciesResult

/**
 * Count and rank already-tokenized `words`, applying the same content-word
 * filter, ordering, and `limit` as `wordFrequencies`, using the crate's
 * built-in stopword set.
 */
export declare function wordFrequenciesFromWords(words: Array<string>, limit: number): import('./contracts/types/standalone.generated').WordFrequenciesFromWordsResult
