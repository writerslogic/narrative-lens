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
module.exports.__napiBindingTarget = bindingTarget
module.exports = nativeBinding
module.exports.ManuscriptContext = nativeBinding.ManuscriptContext
module.exports.aggregatePacing = nativeBinding.aggregatePacing
module.exports.analyzeAuthorCausality = nativeBinding.analyzeAuthorCausality
module.exports.analyzeAuthorEpistemics = nativeBinding.analyzeAuthorEpistemics
module.exports.analyzeAuthorKnowledge = nativeBinding.analyzeAuthorKnowledge
module.exports.analyzeCausality = nativeBinding.analyzeCausality
module.exports.analyzeCharacterVoices = nativeBinding.analyzeCharacterVoices
module.exports.analyzeDialoguePatterns = nativeBinding.analyzeDialoguePatterns
module.exports.analyzeDialogueRealism = nativeBinding.analyzeDialogueRealism
module.exports.analyzeForeshadowing = nativeBinding.analyzeForeshadowing
module.exports.analyzeGaps = nativeBinding.analyzeGaps
module.exports.analyzeHistoricalCatalogue = nativeBinding.analyzeHistoricalCatalogue
module.exports.analyzeManuscript = nativeBinding.analyzeManuscript
module.exports.analyzeManuscriptAsync = nativeBinding.analyzeManuscriptAsync
module.exports.analyzeOpening = nativeBinding.analyzeOpening
module.exports.analyzeOpeningChecked = nativeBinding.analyzeOpeningChecked
module.exports.analyzePacing = nativeBinding.analyzePacing
module.exports.analyzePromiseEvents = nativeBinding.analyzePromiseEvents
module.exports.analyzeResolution = nativeBinding.analyzeResolution
module.exports.analyzeScene = nativeBinding.analyzeScene
module.exports.analyzeSceneChecked = nativeBinding.analyzeSceneChecked
module.exports.analyzeSceneInfoDensity = nativeBinding.analyzeSceneInfoDensity
module.exports.analyzeSmog = nativeBinding.analyzeSmog
module.exports.analyzeSubtext = nativeBinding.analyzeSubtext
module.exports.analyzeSubtextAnnotations = nativeBinding.analyzeSubtextAnnotations
module.exports.analyzeSyntaxTension = nativeBinding.analyzeSyntaxTension
module.exports.analyzeThematicAnnotations = nativeBinding.analyzeThematicAnnotations
module.exports.buildAuthorMentalModel = nativeBinding.buildAuthorMentalModel
module.exports.buildCharacterGenderMap = nativeBinding.buildCharacterGenderMap
module.exports.buildMentalModel = nativeBinding.buildMentalModel
module.exports.buildPromisePayoffLedger = nativeBinding.buildPromisePayoffLedger
module.exports.buildTimeline = nativeBinding.buildTimeline
module.exports.buildVoiceProfile = nativeBinding.buildVoiceProfile
module.exports.buildVoiceProfileChecked = nativeBinding.buildVoiceProfileChecked
module.exports.checkGenreCompliance = nativeBinding.checkGenreCompliance
module.exports.checkGenreComplianceChecked = nativeBinding.checkGenreComplianceChecked
module.exports.checkGrammar = nativeBinding.checkGrammar
module.exports.collectProseExamples = nativeBinding.collectProseExamples
module.exports.compareManuscriptReports = nativeBinding.compareManuscriptReports
module.exports.compareVoices = nativeBinding.compareVoices
module.exports.computeFindingConfidence = nativeBinding.computeFindingConfidence
module.exports.computeNarrativeEntropy = nativeBinding.computeNarrativeEntropy
module.exports.computeReadability = nativeBinding.computeReadability
module.exports.computeReadabilityConfidence = nativeBinding.computeReadabilityConfidence
module.exports.computeSceneConfidence = nativeBinding.computeSceneConfidence
module.exports.defaultManuscriptConfiguration = nativeBinding.defaultManuscriptConfiguration
module.exports.detectGenre = nativeBinding.detectGenre
module.exports.detectGenreSmart = nativeBinding.detectGenreSmart
module.exports.detectThemesSmart = nativeBinding.detectThemesSmart
module.exports.evaluateAgainstGenre = nativeBinding.evaluateAgainstGenre
module.exports.explainPacing = nativeBinding.explainPacing
module.exports.explainReadability = nativeBinding.explainReadability
module.exports.explainShowDontTell = nativeBinding.explainShowDontTell
module.exports.explainTension = nativeBinding.explainTension
module.exports.explainToneShift = nativeBinding.explainToneShift
module.exports.explainWhiteRoom = nativeBinding.explainWhiteRoom
module.exports.extractDialogue = nativeBinding.extractDialogue
module.exports.extractDialogueChecked = nativeBinding.extractDialogueChecked
module.exports.extractNamedEntities = nativeBinding.extractNamedEntities
module.exports.extractPersons = nativeBinding.extractPersons
module.exports.genreFromLabel = nativeBinding.genreFromLabel
module.exports.getGenreProfile = nativeBinding.getGenreProfile
module.exports.getStructureTemplate = nativeBinding.getStructureTemplate
module.exports.getTensionMetrics = nativeBinding.getTensionMetrics
module.exports.listManuscriptRules = nativeBinding.listManuscriptRules
module.exports.listStructureTemplates = nativeBinding.listStructureTemplates
module.exports.loadVerifiedModel = nativeBinding.loadVerifiedModel
module.exports.measureFindingConfidence = nativeBinding.measureFindingConfidence
module.exports.measureNarrativeUncertainty = nativeBinding.measureNarrativeUncertainty
module.exports.measureSemanticNovelty = nativeBinding.measureSemanticNovelty
module.exports.measureVoiceDrift = nativeBinding.measureVoiceDrift
module.exports.measureVoiceDriftFromText = nativeBinding.measureVoiceDriftFromText
module.exports.parseManuscriptReport = nativeBinding.parseManuscriptReport
module.exports.reciprocalRankFusion = nativeBinding.reciprocalRankFusion
module.exports.resolveAuthorCoreference = nativeBinding.resolveAuthorCoreference
module.exports.resolveCoreferences = nativeBinding.resolveCoreferences
module.exports.resolveEntities = nativeBinding.resolveEntities
module.exports.resolveEntitiesWithCorrections = nativeBinding.resolveEntitiesWithCorrections
module.exports.suggestBestTemplate = nativeBinding.suggestBestTemplate
module.exports.trackEpistemics = nativeBinding.trackEpistemics
module.exports.trackThematicArgument = nativeBinding.trackThematicArgument
module.exports.trackWorldState = nativeBinding.trackWorldState
module.exports.trackWorldStateCurrent = nativeBinding.trackWorldStateCurrent
module.exports.trainAndFindNearest = nativeBinding.trainAndFindNearest
module.exports.trainAndSimilarity = nativeBinding.trainAndSimilarity
module.exports.validateStructure = nativeBinding.validateStructure
module.exports.wordFrequencies = nativeBinding.wordFrequencies
module.exports.wordFrequenciesFromWords = nativeBinding.wordFrequenciesFromWords
