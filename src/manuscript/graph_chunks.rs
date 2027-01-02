use super::{Error, Result};
use narrative_graph::{
    Context, DocumentAnalysis, GapKind, LongDocument, NarrativeGraphError, Options, ReadLimits,
    analyze_long_document_in, analyze_long_document_with_feedback,
};

impl From<NarrativeGraphError> for Error {
    fn from(error: NarrativeGraphError) -> Self {
        match error {
            NarrativeGraphError::InvalidConfidenceThreshold(_)
            | NarrativeGraphError::InvalidEvidenceSpan(_)
            | NarrativeGraphError::InvalidEvidenceConfidence(_)
            | NarrativeGraphError::InvalidReaderEvidence
            | NarrativeGraphError::TextTooLong { .. } => Self::InvalidInput(error.to_string()),
            _ => Self::AnalysisFailed(error.to_string()),
        }
    }
}

/// Extract Graph evidence in the manuscript's original UTF-8 byte coordinates.
/// For coverage gaps at section boundaries, use [`narrative_graph::analyze_long_document_in`].
///
/// # Errors
/// Returns an error if extraction fails or the section budget leaves an unread suffix.
pub fn extract_graph(text: &str, options: &Options) -> Result<DocumentAnalysis> {
    let read = extract(text, options, &Context::default())?;
    if read
        .gaps
        .last()
        .is_some_and(|gap| gap.reason == GapKind::SectionBudget)
    {
        return Err(Error::InvalidInput(
            "manuscript exceeds Graph's section budget".into(),
        ));
    }
    Ok(read.document)
}

pub(super) fn extract(text: &str, options: &Options, context: &Context) -> Result<LongDocument> {
    analyze_long_document_in(text, options, context, &[], ReadLimits::default())
        .map_err(Error::from)
}

pub(super) fn extract_with(
    text: &str,
    options: &Options,
    context: Context,
    feedback: impl FnMut(usize, &str, &Context) -> Result<Option<Context>>,
) -> Result<LongDocument> {
    analyze_long_document_with_feedback(
        text,
        options,
        &context,
        &[],
        ReadLimits::default(),
        feedback,
    )
}
