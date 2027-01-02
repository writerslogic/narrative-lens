//! English Zipf frequencies and ranked spelling suggestions from BluePencil's Lens lexicon.

pub use bluepencil::analysis::spelling::{spelling_suggestions, zipf_frequency};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lens_lexicon_preserves_name_and_motif_cutoffs() {
        assert_eq!(zipf_frequency("Bread"), 4.5);
        assert_eq!(zipf_frequency("California"), 5.0);
        assert_eq!(zipf_frequency("Adeline"), 0.0);
        assert_eq!(zipf_frequency("CAFÉ"), 3.75);
    }

    #[test]
    fn raw_suggestions_rank_by_distance_before_frequency() {
        assert_eq!(spelling_suggestions("CAFÉ", 2), ["café", "cafe"]);
        assert_eq!(
            spelling_suggestions("Recieved", 2),
            ["relieved", "received"]
        );
        assert!(spelling_suggestions("Recieved", 0).is_empty());
    }
}
