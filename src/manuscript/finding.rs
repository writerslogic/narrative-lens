use crate::{Error, Result};
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Suggestion,
    Warning,
    Error,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextRange {
    pub byte_start: usize,
    pub byte_end: usize,
    pub utf16_start: u32,
    pub utf16_end: u32,
}
impl TextRange {
    /// Zero-based, half-open offsets into the exact original scene text.
    pub fn new(text: &str, start: usize, end: usize) -> Result<Self> {
        if start > end
            || end > text.len()
            || !text.is_char_boundary(start)
            || !text.is_char_boundary(end)
        {
            return Err(Error::InvalidInput(
                "range must follow UTF-8 boundaries within the original text".into(),
            ));
        }
        let utf16_start = u32::try_from(text[..start].encode_utf16().count())
            .map_err(|_| Error::InvalidInput("text exceeds UTF-16 offset limit".into()))?;
        let utf16_end = utf16_start
            .checked_add(
                u32::try_from(text[start..end].encode_utf16().count())
                    .map_err(|_| Error::InvalidInput("range exceeds UTF-16 offset limit".into()))?,
            )
            .ok_or_else(|| Error::InvalidInput("range exceeds UTF-16 offset limit".into()))?;
        Ok(Self {
            byte_start: start,
            byte_end: end,
            utf16_start,
            utf16_end,
        })
    }
    /// Same result as `new`, with UTF-16 offsets taken from a shared index.
    pub(crate) fn indexed(
        offsets: &crate::substrate::offsets::OffsetIndex<'_>,
        start: usize,
        end: usize,
    ) -> Result<Self> {
        let text = offsets.text();
        if start > end
            || end > text.len()
            || !text.is_char_boundary(start)
            || !text.is_char_boundary(end)
        {
            return Err(Error::InvalidInput(
                "range must follow UTF-8 boundaries within the original text".into(),
            ));
        }
        let unit = |byte| {
            offsets
                .utf16(byte)
                .ok_or_else(|| Error::InvalidInput("range exceeds UTF-16 offset limit".into()))
        };
        Ok(Self {
            byte_start: start,
            byte_end: end,
            utf16_start: unit(start)?,
            utf16_end: unit(end)?,
        })
    }
    pub fn from_utf16(text: &str, start: u32, end: u32) -> Result<Self> {
        if start > end {
            return Err(Error::InvalidInput("UTF-16 start exceeds end".into()));
        }
        let mut units = 0;
        let mut byte_start = None;
        for (offset, len) in text
            .char_indices()
            .map(|(i, ch)| (i, ch.len_utf16() as u32))
            .chain(std::iter::once((text.len(), 0)))
        {
            if units == start {
                byte_start = Some(offset);
            }
            if units == end {
                if let Some(byte_start) = byte_start {
                    return Ok(Self {
                        byte_start,
                        byte_end: offset,
                        utf16_start: start,
                        utf16_end: end,
                    });
                }
                break;
            }
            if units > end {
                break;
            }
            units = units
                .checked_add(len)
                .ok_or_else(|| Error::InvalidInput("text exceeds UTF-16 offset limit".into()))?;
        }
        Err(Error::InvalidInput(
            "UTF-16 range splits a surrogate pair or exceeds text".into(),
        ))
    }
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceRole {
    Primary,
    Conflict,
    Context,
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceContext {
    pub before: String,
    pub after: String,
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub document_id: String,
    pub scene_id: String,
    pub range: TextRange,
    pub quote: String,
    pub role: EvidenceRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<EvidenceContext>,
}
impl Evidence {
    pub(crate) fn indexed(
        document: &str,
        scene: &str,
        offsets: &crate::substrate::offsets::OffsetIndex<'_>,
        start: usize,
        end: usize,
        role: EvidenceRole,
    ) -> Result<Self> {
        let text = offsets.text();
        let range = TextRange::indexed(offsets, start, end)?;
        Ok(Self {
            document_id: document.into(),
            scene_id: scene.into(),
            range,
            quote: text[start..end].into(),
            role,
            context: Some(context(text, start, end)),
        })
    }
    pub fn new(
        document: &str,
        scene: &str,
        text: &str,
        start: usize,
        end: usize,
        role: EvidenceRole,
    ) -> Result<Self> {
        let range = TextRange::new(text, start, end)?;
        Ok(Self {
            document_id: document.into(),
            scene_id: scene.into(),
            range,
            quote: text[start..end].into(),
            role,
            context: Some(context(text, start, end)),
        })
    }
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Scope {
    Passage { scene_id: String },
    Scene { scene_id: String },
    Manuscript { scene_ids: Vec<String> },
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfidenceSource {
    Heuristic,
    Model,
    Calibrated,
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Confidence {
    pub score: f64,
    pub source: ConfidenceSource,
    pub method: String,
    pub calibration_id: Option<String>,
}
impl Confidence {
    pub fn heuristic(score: f64, method: &str) -> Self {
        assert!(score.is_finite(), "confidence must be finite");
        Self {
            score: score.clamp(0.0, 1.0),
            source: ConfidenceSource::Heuristic,
            method: method.into(),
            calibration_id: None,
        }
    }
}
#[cfg_attr(feature = "bindings", derive(ts_rs::TS, schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub document_id: String,
    #[cfg_attr(feature = "bindings", ts(type = "RuleId"))]
    pub rule_id: String,
    pub analyzer: String,
    pub severity: Severity,
    pub message: String,
    pub suggestion: String,
    pub confidence: Confidence,
    pub scope: Scope,
    /// Primary passage first; contradictory passages carry the Conflict role.
    /// Aggregate findings may have no pinpoint evidence; their scope is explicit.
    pub evidence: Vec<Evidence>,
    pub fingerprint: String,
}

/// Adapts the existing UTF-16 grammar API without changing its result types.
pub fn adapt_grammar(
    document: &str,
    scene: &str,
    text: &str,
    legacy: &crate::craft::grammar::GrammarFinding,
) -> Result<Finding> {
    super::config::validate_id(document)?;
    super::config::validate_id(scene)?;
    let offsets = crate::substrate::offsets::OffsetIndex::new(text)?;
    let start = offsets
        .byte(legacy.utf16_start)
        .ok_or_else(|| Error::InvalidInput("invalid grammar UTF-16 start".into()))?;
    let end = offsets
        .byte(legacy.utf16_end)
        .ok_or_else(|| Error::InvalidInput("invalid grammar UTF-16 end".into()))?;
    if start > end {
        return Err(Error::InvalidInput("grammar range is reversed".into()));
    }
    let range = TextRange {
        byte_start: start,
        byte_end: end,
        utf16_start: legacy.utf16_start,
        utf16_end: legacy.utf16_end,
    };
    let mut finding = grammar_finding(
        document,
        scene,
        text,
        range,
        &legacy.kind,
        &legacy.message,
        &legacy.replacements,
    );
    super::assign_fingerprints(document, std::slice::from_mut(&mut finding))?;
    Ok(finding)
}

pub(crate) fn adapt_grammar_indexed(
    document: &str,
    scene: &str,
    offsets: &crate::substrate::offsets::OffsetIndex<'_>,
    finding: &bluepencil::analysis::grammar::GrammarFinding,
) -> Result<Finding> {
    let range = TextRange::indexed(offsets, finding.span.start, finding.span.end)?;
    Ok(grammar_finding(
        document,
        scene,
        offsets.text(),
        range,
        &finding.kind.into(),
        &finding.message,
        &finding.replacements,
    ))
}

fn grammar_finding(
    document: &str,
    scene: &str,
    text: &str,
    range: TextRange,
    kind: &crate::craft::grammar::FindingKind,
    message: &str,
    replacements: &[String],
) -> Finding {
    use crate::craft::grammar::FindingKind;
    let (start, end) = (range.byte_start, range.byte_end);
    let (rule, severity, score) = match kind {
        FindingKind::Repetition => ("NL-GRAMMAR-REPETITION", Severity::Warning, 0.8),
        FindingKind::Whitespace => ("NL-GRAMMAR-WHITESPACE", Severity::Info, 0.8),
        FindingKind::Spelling => ("NL-GRAMMAR-SPELLING", Severity::Suggestion, 0.5),
        FindingKind::Capitalization => ("NL-GRAMMAR-CAPITALIZATION", Severity::Suggestion, 0.8),
    };
    Finding {
        document_id: document.into(),
        rule_id: rule.into(),
        analyzer: "grammar".into(),
        severity,
        message: message.to_owned(),
        suggestion: replacements.join(", "),
        confidence: Confidence::heuristic(
            score,
            "legacy-grammar-v1; dictionary absence is not proof of misspelling",
        ),
        scope: Scope::Passage {
            scene_id: scene.into(),
        },
        evidence: vec![Evidence {
            document_id: document.into(),
            scene_id: scene.into(),
            quote: text[start..end].into(),
            role: EvidenceRole::Primary,
            context: Some(context(text, start, end)),
            range,
        }],
        fingerprint: String::new(),
    }
}

/// Adapter for legacy explanations that have no source span. Never invents one.
#[deprecated(
    since = "0.2.0",
    note = "build a `Finding` with located `Evidence::new` spans; unlocated legacy explanations are not emitted by the facade"
)]
pub fn adapt_explanation(
    document_id: &str,
    rule_id: &str,
    scene_ids: Vec<String>,
    legacy: &crate::substrate::explain::ExplainedFinding,
) -> Finding {
    let mut finding = Finding {
        document_id: document_id.into(),
        rule_id: rule_id.into(),
        analyzer: legacy.finding_type.clone(),
        severity: match legacy.severity.as_str() {
            "warning" => Severity::Warning,
            "error" => Severity::Error,
            "info" => Severity::Info,
            _ => Severity::Suggestion,
        },
        message: legacy.explanation.clone(),
        suggestion: legacy.suggestion.clone(),
        confidence: Confidence::heuristic(
            if legacy.confidence.is_nan() {
                0.0
            } else {
                legacy.confidence.clamp(0.0, 1.0)
            },
            "legacy-explanation-v1; uncalibrated",
        ),
        scope: Scope::Manuscript { scene_ids },
        evidence: Vec::new(),
        fingerprint: String::new(),
    };
    finding.fingerprint = super::comparison::fingerprint(
        &super::comparison::contextual_anchor(document_id, &finding),
        0,
    );
    finding
}

pub(crate) fn context(text: &str, start: usize, end: usize) -> EvidenceContext {
    let before = text[..start]
        .chars()
        .rev()
        .take_while(|ch| !matches!(ch, '.' | '!' | '?' | '\n' | '\r'))
        .take(64)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    let mut after = String::new();
    for ch in text[end..].chars().take(64) {
        after.push(ch);
        if matches!(ch, '.' | '!' | '?' | '\n' | '\r') {
            break;
        }
    }
    EvidenceContext { before, after }
}

pub(super) fn evidence_heap_bytes(e: &Evidence) -> usize {
    e.document_id.capacity()
        + e.scene_id.capacity()
        + e.quote.capacity()
        + e.context
            .as_ref()
            .map_or(0, |c| c.before.capacity() + c.after.capacity())
}

pub(super) fn finding_heap_bytes(f: &Finding) -> usize {
    f.document_id.capacity()
        + f.rule_id.capacity()
        + f.analyzer.capacity()
        + f.message.capacity()
        + f.suggestion.capacity()
        + f.fingerprint.capacity()
        + f.confidence.method.capacity()
        + f.confidence
            .calibration_id
            .as_ref()
            .map_or(0, String::capacity)
        + match &f.scope {
            Scope::Passage { scene_id } | Scope::Scene { scene_id } => scene_id.capacity(),
            Scope::Manuscript { scene_ids } => {
                scene_ids.capacity() * size_of::<String>()
                    + scene_ids.iter().map(String::capacity).sum::<usize>()
            }
        }
        + f.evidence.capacity() * size_of::<Evidence>()
        + f.evidence.iter().map(evidence_heap_bytes).sum::<usize>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::substrate::{confidence::ConfidenceBasis, explain::ExplainedFinding};

    #[test]
    fn indexed_evidence_equals_direct_evidence() {
        let text = "Zoë très 🌙 peu. Ünï very 🌙🌙 end very";
        let offsets = crate::substrate::offsets::OffsetIndex::new(text).unwrap();
        for start in 0..=text.len() {
            for end in start..=text.len() + 1 {
                let direct = Evidence::new("d", "s", text, start, end, EvidenceRole::Primary);
                let indexed =
                    Evidence::indexed("d", "s", &offsets, start, end, EvidenceRole::Primary);
                assert_eq!(direct.ok(), indexed.ok(), "{start}..{end}");
            }
        }
    }

    #[test]
    #[allow(deprecated)]
    fn adapt_explanation_accepts_non_finite_legacy_confidence() {
        let legacy = |confidence| ExplainedFinding {
            finding_type: "pacing".into(),
            severity: "info".into(),
            title: "Slow stretch".into(),
            explanation: "The middle scenes repeat one beat.".into(),
            evidence: "scenes 2-4".into(),
            suggestion: "Trim one repeat.".into(),
            confidence,
            confidence_basis: ConfidenceBasis::HeuristicRule,
            calibrated: false,
        };
        for (input, expected) in [
            (f64::NAN, 0.0),
            (f64::INFINITY, 1.0),
            (f64::NEG_INFINITY, 0.0),
            (0.25, 0.25),
        ] {
            let finding = adapt_explanation("doc", "NL-RULE", vec![], &legacy(input));
            assert_eq!(finding.confidence.score, expected, "input {input}");
        }
    }
}
