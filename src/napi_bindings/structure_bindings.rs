//! `structure` category napi bindings. See `napi_bindings/mod.rs` for the pattern.

use napi_derive::napi;

use crate::structure::{
    author_events, foreshadow, genre, genre_compliance, narrative_entropy, opening_analysis,
    promise_payoff, structure, thematic_argument, theme,
};

fn finite(value: f64) -> napi::Result<f64> {
    super::finite_range(value, -f64::MAX, f64::MAX)
}

fn finite_all(values: &[f64]) -> napi::Result<()> {
    values.iter().try_for_each(|v| finite(*v).map(|_| ()))
}

#[napi(
    js_name = "analyzeThematicAnnotations",
    ts_args_type = "manuscript: import('./contracts/types/manuscript').Manuscript, theses: import('./contracts/types/standalone.generated').AuthorThematicThesis[], annotations: import('./contracts/types/standalone.generated').AuthorThematicAnnotation[]",
    ts_return_type = "import('./contracts/types/standalone.generated').AnalyzeThematicAnnotationsResult"
)]
pub fn analyze_thematic_annotations(
    manuscript: serde_json::Value,
    theses: serde_json::Value,
    annotations: serde_json::Value,
) -> napi::Result<serde_json::Value> {
    let manuscript = super::decode_input(manuscript, "invalid manuscript object")?;
    let theses: Vec<thematic_argument::AuthorThematicThesis> =
        super::decode_input(theses, "invalid author thematic theses")?;
    let annotations: Vec<thematic_argument::AuthorThematicAnnotation> =
        super::decode_input(annotations, "invalid author thematic annotations")?;
    let result =
        thematic_argument::analyze_thematic_annotations(&manuscript, &theses, &annotations)
            .map_err(super::reason)?;
    super::encode_result(result)
}

#[napi(
    js_name = "analyzePromiseEvents",
    ts_args_type = "manuscript: import('./contracts/types/manuscript').Manuscript, events: import('./contracts/types/standalone.generated').AuthorPromiseEvent[]",
    ts_return_type = "import('./contracts/types/standalone.generated').AnalyzePromiseEventsResult"
)]
pub fn analyze_promise_events(
    manuscript: serde_json::Value,
    events: serde_json::Value,
) -> napi::Result<serde_json::Value> {
    let manuscript = super::decode_input(manuscript, "invalid manuscript object")?;
    let events: Vec<author_events::AuthorPromiseEvent> =
        super::decode_input(events, "invalid author promise events")?;
    let ledger =
        author_events::analyze_promise_events(&manuscript, &events).map_err(super::reason)?;
    super::encode_result(ledger)
}

/// Look up a built-in narrative structure template by name.
#[napi(
    js_name = "getStructureTemplate",
    ts_return_type = "import('./contracts/types/standalone.generated').GetStructureTemplateResult"
)]
pub fn get_structure_template(name: String) -> napi::Result<serde_json::Value> {
    let result = structure::get_structure_template(&name).map_err(super::reason)?;
    super::encode_result(result)
}

/// Score how well a set of scene tensions/purposes matches a structure template.
#[napi(
    js_name = "validateStructure",
    ts_return_type = "import('./contracts/types/standalone.generated').ValidateStructureResult"
)]
pub fn validate_structure(
    template_name: String,
    scene_tensions: Vec<f64>,
    scene_purposes: Vec<String>,
) -> napi::Result<serde_json::Value> {
    let result = structure::validate_structure(&template_name, scene_tensions, scene_purposes)
        .map_err(super::reason)?;
    super::encode_result(result)
}

/// Suggest the best-fitting structure template for a set of scene tensions/purposes.
#[napi(js_name = "suggestBestTemplate", ts_return_type = "string")]
pub fn suggest_best_template(
    scene_tensions: Vec<f64>,
    scene_purposes: Vec<String>,
) -> napi::Result<serde_json::Value> {
    let result = structure::suggest_best_template(scene_tensions, scene_purposes)
        .map_err(super::reason)?;
    super::encode_result(result)
}

/// Analyze foreshadowing setup-payoff arcs across scenes.
#[napi(
    js_name = "analyzeForeshadowing",
    ts_return_type = "import('./contracts/types/standalone.generated').AnalyzeForeshadowingResult"
)]
pub fn analyze_foreshadowing(
    scenes_tokens: Vec<Vec<String>>,
    total_scenes: f64,
) -> napi::Result<serde_json::Value> {
    let result =
        foreshadow::analyze_foreshadowing(scenes_tokens, super::unsigned_index(total_scenes)?);
    super::encode_result(result)
}

/// Build the promise-payoff ledger from analysis data.
#[napi(
    js_name = "buildPromisePayoffLedger",
    ts_return_type = "import('./contracts/types/standalone.generated').BuildPromisePayoffLedgerResult"
)]
pub fn build_promise_payoff_ledger(
    scenes: Vec<String>,
    scene_word_counts: Vec<f64>,
    genre: String,
    foreshadowing_items: Vec<(String, f64, bool)>,
    character_first_appearances: Vec<(String, f64)>,
    structure_template: String,
    total_scenes: f64,
) -> napi::Result<serde_json::Value> {
    let scene_refs: Vec<&str> = scenes.iter().map(|s| s.as_str()).collect();
    super::matching_lengths(&[scenes.len(), scene_word_counts.len()])?;
    let word_counts: Vec<usize> = scene_word_counts
        .into_iter()
        .map(super::unsigned_index)
        .collect::<napi::Result<_>>()?;
    let foreshadowing: Vec<(String, usize, bool)> = foreshadowing_items
        .into_iter()
        .map(|(desc, scene, resolved)| Ok((desc, super::unsigned_index(scene)?, resolved)))
        .collect::<napi::Result<_>>()?;
    let characters: Vec<(String, usize)> = character_first_appearances
        .into_iter()
        .map(|(name, scene)| Ok((name, super::unsigned_index(scene)?)))
        .collect::<napi::Result<_>>()?;
    let scene_count = super::unsigned_index(total_scenes)?;
    if scene_count != scenes.len() {
        return Err(super::reason("totalScenes must match the supplied scenes"));
    }
    let result = promise_payoff::build_promise_payoff_ledger(
        &scene_refs,
        &word_counts,
        &genre,
        &foreshadowing,
        &characters,
        &structure_template,
        scene_count,
    )
    .map_err(super::reason)?;
    super::encode_result(result)
}

/// Analyze the opening pages of a manuscript for hook strength and agent appeal.
///
/// `fullManuscriptVoiceFingerprint` is not used for scoring: a non-empty value only adds
/// a diagnostic. Use `analyzeOpeningChecked` with a typed baseline for voice comparison.
#[napi(
    js_name = "analyzeOpening",
    ts_return_type = "import('./contracts/types/standalone.generated').AnalyzeOpeningResult"
)]
pub fn analyze_opening(
    text: String,
    genre: String,
    full_manuscript_voice_fingerprint: Option<Vec<f64>>,
) -> napi::Result<serde_json::Value> {
    let mut result =
        opening_analysis::analyze_opening_checked(&text, &genre, None).map_err(super::reason)?;
    if full_manuscript_voice_fingerprint.is_some_and(|values| !values.is_empty()) {
        result.diagnostics.push("legacy_voice_vector_has_no_declared_feature_contract;use_analyzeOpeningChecked_with_typed_baseline".into());
    }
    super::encode_result(result)
}

#[napi(
    js_name = "analyzeOpeningChecked",
    ts_args_type = "text: string, genre: string, baseline?: import('./contracts/types/standalone.generated').CharacterVoiceProfile",
    ts_return_type = "import('./contracts/types/standalone.generated').AnalyzeOpeningResult"
)]
pub fn analyze_opening_checked(
    text: String,
    genre: String,
    baseline: Option<super::craft::CharacterVoiceProfileInput>,
) -> napi::Result<serde_json::Value> {
    let baseline = baseline.map(super::craft::to_character_voice_profile);
    let result = opening_analysis::analyze_opening_checked(&text, &genre, baseline.as_ref())
        .map_err(super::reason)?;
    super::encode_result(result)
}

/// Check a manuscript's compliance with genre conventions.
#[napi(
    js_name = "checkGenreCompliance",
    ts_return_type = "import('./contracts/types/standalone.generated').CheckGenreComplianceResult"
)]
pub fn check_genre_compliance(
    genre: String,
    has_hea: bool,
    has_solution: bool,
    has_ticking_clock: bool,
    protagonist_survives: bool,
    character_growth: bool,
    worldbuilding_present: bool,
    word_count: f64,
    structure_health: f64,
    tension_arc_shape: String,
) -> napi::Result<serde_json::Value> {
    finite(structure_health)?;
    let result = genre_compliance::check_genre_compliance_checked(
        &genre,
        &genre_compliance::GenreEvidence {
            has_hea: Some(has_hea),
            has_solution: Some(has_solution),
            has_ticking_clock: Some(has_ticking_clock),
            protagonist_survives: Some(protagonist_survives),
            character_growth: Some(character_growth),
            worldbuilding_present: Some(worldbuilding_present),
            word_count: Some(super::unsigned_index(word_count)?),
            structure_health: Some(structure_health),
            tension_arc_shape: Some(tension_arc_shape),
            ..Default::default()
        },
    )
    .map_err(super::reason)?;
    super::encode_result(result)
}

#[napi(
    js_name = "checkGenreComplianceChecked",
    ts_args_type = "genre: string, evidence: Partial<import('./contracts/types/standalone.generated').GenreEvidence>",
    ts_return_type = "import('./contracts/types/standalone.generated').CheckGenreComplianceResult"
)]
pub fn check_genre_compliance_checked(
    genre: String,
    evidence: serde_json::Value,
) -> napi::Result<serde_json::Value> {
    let evidence = super::decode_input(evidence, "invalid genre evidence")?;
    let result = genre_compliance::check_genre_compliance_checked(&genre, &evidence)
        .map_err(super::reason)?;
    super::encode_result(result)
}

/// Compute narrative entropy (information-pacing) across the manuscript.
// Approximate: `EntropyDiagnosis::Mixed` is recursive (`Vec<Box<EntropyDiagnosis>>`);
// typed as `Array<unknown>` rather than inlining the self-referential union.
#[napi(
    js_name = "computeNarrativeEntropy",
    ts_return_type = "import('./contracts/types/standalone.generated').ComputeNarrativeEntropyResult"
)]
pub fn compute_narrative_entropy(
    scenes: Vec<String>,
    themes: Vec<(String, f64)>,
    structure_template: String,
    genre: String,
    character_arcs: Vec<(String, String)>,
) -> napi::Result<serde_json::Value> {
    let scene_refs: Vec<&str> = scenes.iter().map(|s| s.as_str()).collect();
    themes.iter().try_for_each(|(_, v)| finite(*v).map(|_| ()))?;
    let result = narrative_entropy::compute_narrative_entropy_checked(
        &scene_refs,
        &themes,
        &structure_template,
        &genre,
        &character_arcs,
    )
    .map_err(super::reason)?;
    super::encode_result(result)
}

#[napi(
    js_name = "measureNarrativeUncertainty",
    ts_args_type = "manuscript: import('./contracts/types/manuscript').Manuscript, observations: import('./contracts/types/standalone.generated').SuppliedUncertainty[]",
    ts_return_type = "import('./contracts/types/standalone.generated').MeasureNarrativeUncertaintyResult"
)]
pub fn measure_narrative_uncertainty(
    manuscript: serde_json::Value,
    observations: serde_json::Value,
) -> napi::Result<serde_json::Value> {
    let manuscript = super::decode_input(manuscript, "invalid manuscript object")?;
    let observations: Vec<narrative_entropy::SuppliedUncertainty> =
        super::decode_input(observations, "invalid uncertainty observations")?;
    let result = narrative_entropy::measure_narrative_uncertainty(&manuscript, &observations)
        .map_err(super::reason)?;
    super::encode_result(result)
}

#[napi(
    js_name = "measureSemanticNovelty",
    ts_args_type = "embeddings: number[][], options?: Partial<import('./contracts/types/standalone.generated').SemanticNoveltyOptions>",
    ts_return_type = "import('./contracts/types/standalone.generated').MeasureSemanticNoveltyResult"
)]
pub fn measure_semantic_novelty(
    embeddings: Vec<Vec<f64>>,
    options: Option<serde_json::Value>,
) -> napi::Result<serde_json::Value> {
    let options = super::decode_input(
        options.unwrap_or_else(|| serde_json::json!({})),
        "invalid semantic novelty options",
    )?;
    let result = narrative_entropy::measure_semantic_novelty(&embeddings, &options)
        .map_err(super::reason)?;
    super::encode_result(result)
}

/// Map a writer-declared genre label to a canonical genre, if recognized.
#[napi(
    js_name = "genreFromLabel",
    ts_return_type = "import('./contracts/types/standalone.generated').GenreFromLabelResult"
)]
pub fn genre_from_label(label: String) -> napi::Result<serde_json::Value> {
    let result = genre::genre_from_label(&label);
    super::encode_result(result)
}

/// Detect genre using SBERT cosine similarity against genre descriptions when the
/// model is available, degrading to the keyword/prose-stats heuristic otherwise.
#[napi(
    js_name = "detectGenre",
    ts_return_type = "import('./contracts/types/standalone.generated').DetectGenreResult"
)]
pub fn detect_genre(
    themes: Vec<String>,
    tension_pattern: Vec<f64>,
    dialogue_ratio: f64,
    fkgl: f64,
) -> napi::Result<serde_json::Value> {
    finite_all(&tension_pattern)?;
    super::finite_range(dialogue_ratio, 0.0, 1.0)?;
    finite(fkgl)?;
    let result = genre::detect_genre(themes, tension_pattern, dialogue_ratio, fkgl);
    super::encode_result(result)
}

/// Detect genre from a raw manuscript sample using SBERT cosine similarity when
/// available, falling back to the label/theme-driven `detectGenre` otherwise.
#[napi(
    js_name = "detectGenreSmart",
    ts_return_type = "import('./contracts/types/standalone.generated').DetectGenreSmartResult"
)]
pub fn detect_genre_smart(
    sample_text: String,
    themes: Vec<String>,
    tension_pattern: Vec<f64>,
    dialogue_ratio: f64,
    fkgl: f64,
) -> napi::Result<serde_json::Value> {
    finite_all(&tension_pattern)?;
    super::finite_range(dialogue_ratio, 0.0, 1.0)?;
    finite(fkgl)?;
    let result =
        genre::detect_genre_smart(&sample_text, themes, tension_pattern, dialogue_ratio, fkgl);
    super::encode_result(result)
}

/// Evaluate manuscript metrics against a genre's expected quantitative profile.
#[napi(
    js_name = "evaluateAgainstGenre",
    ts_return_type = "import('./contracts/types/standalone.generated').EvaluateAgainstGenreResult"
)]
pub fn evaluate_against_genre(
    genre_label: String,
    fkgl: f64,
    velocity: f64,
    dialogue_ratio: f64,
    tension_variance: f64,
    tonal_whiplash_count: f64,
    word_count: f64,
) -> napi::Result<serde_json::Value> {
    let genre = genre::genre_from_label(&genre_label).ok_or_else(|| {
        napi::Error::from_reason(format!("Unknown genre label: '{}'", genre_label))
    })?;
    finite(fkgl)?;
    super::finite_range(velocity, 0.0, u32::MAX as f64)?;
    super::finite_range(dialogue_ratio, 0.0, 1.0)?;
    finite(tension_variance)?;
    let result = genre::evaluate_against_genre(
        genre,
        fkgl,
        velocity,
        dialogue_ratio,
        tension_variance,
        super::unsigned_index(tonal_whiplash_count)?,
        super::unsigned_index(word_count)?,
    );
    super::encode_result(result)
}

/// Get the expected quantitative profile for a genre, by label.
#[napi(
    js_name = "getGenreProfile",
    ts_return_type = "import('./contracts/types/standalone.generated').GetGenreProfileResult"
)]
pub fn get_genre_profile(genre_label: String) -> napi::Result<serde_json::Value> {
    let genre = genre::genre_from_label(&genre_label).ok_or_else(|| {
        napi::Error::from_reason(format!("Unknown genre label: '{}'", genre_label))
    })?;
    let result = genre::get_genre_profile(genre);
    super::encode_result(result)
}

/// Detect themes using SBERT if available, falling back to keyword detection.
#[napi(
    js_name = "detectThemesSmart",
    ts_return_type = "import('./contracts/types/standalone.generated').DetectThemesSmartResult"
)]
pub fn detect_themes_smart(
    scenes: Vec<String>,
    scenes_tokens: Vec<Vec<String>>,
) -> napi::Result<serde_json::Value> {
    let result =
        theme::detect_themes_smart(&scenes, &scenes_tokens).map_err(super::reason)?;
    super::encode_result(result)
}

/// Analyze how detected themes evolve and resolve across the manuscript.
#[napi(
    js_name = "analyzeResolution",
    ts_return_type = "import('./contracts/types/standalone.generated').AnalyzeResolutionResult"
)]
pub fn analyze_resolution(
    scene_themes: Vec<std::collections::HashMap<String, f64>>,
) -> napi::Result<serde_json::Value> {
    scene_themes
        .iter()
        .flat_map(|scene| scene.values())
        .try_for_each(|v| finite(*v).map(|_| ()))?;
    let result = theme::analyze_resolution(&scene_themes);
    super::encode_result(result)
}
