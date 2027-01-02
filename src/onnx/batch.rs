//! Token batches and model heads shared by the ONNX Runtime and tract backends.

use super::checked::{ModelFailure, ModelKind, input_elements, tensor_shape};
use super::decode::{decode_entities, masked_mean_pool};
use super::model::{ModelMetadata, NER_LABEL_NAMES};
use tokenizers::{EncodeInput, Encoding, Tokenizer};

/// Tokenized rows padded to the longest one, as row-major `[rows, tokens]` inputs. The zero
/// attention mask keeps padding out of every result.
pub(super) struct Batch {
    pub rows: usize,
    pub tokens: usize,
    pub ids: Vec<i64>,
    pub mask: Vec<i64>,
    pub type_ids: Vec<i64>,
    encodings: Vec<Encoding>,
}

impl Batch {
    /// Encodes each text, or each premise and hypothesis pair, as one row.
    pub fn encode<'s, I: Copy + Into<EncodeInput<'s>>>(
        tokenizer: &Tokenizer,
        metadata: &ModelMetadata,
        inputs: &[I],
        needs_type_ids: bool,
        tokenization_failure: &'static str,
    ) -> Result<Self, ModelFailure> {
        let mut encodings = Vec::with_capacity(inputs.len());
        for &input in inputs {
            let encoding = tokenizer
                .encode(input, true)
                .map_err(|_| ModelFailure::execution(tokenization_failure))?;
            metadata.validate_tokens(encoding.len())?;
            encodings.push(encoding);
        }
        let rows = encodings.len();
        let tokens = encodings.iter().map(Encoding::len).max().unwrap_or(0);
        let elements = input_elements(rows, tokens)?;
        let padded = |values: fn(&Encoding) -> &[u32], padding: i64| {
            let mut flat = Vec::with_capacity(elements);
            for (row, encoding) in encodings.iter().enumerate() {
                flat.extend(values(encoding).iter().map(|&value| i64::from(value)));
                flat.resize((row + 1) * tokens, padding);
            }
            flat
        };
        Ok(Self {
            rows,
            tokens,
            ids: padded(Encoding::get_ids, metadata.padding_id()),
            mask: padded(Encoding::get_attention_mask, 0),
            type_ids: if needs_type_ids {
                padded(Encoding::get_type_ids, 0)
            } else {
                Vec::new()
            },
            encodings: if metadata.identity.kind == ModelKind::Ner {
                encodings
            } else {
                Vec::new()
            },
        })
    }

    /// Mean-pools a `[rows, tokens, width]` output over each row's real tokens.
    pub fn pooled(&self, shape: &[i64], data: &[f32]) -> Result<Vec<Vec<f64>>, ModelFailure> {
        tensor_shape(shape, &[Some(self.rows), Some(self.tokens), None], data)?;
        Ok(masked_mean_pool(
            data,
            &self.mask,
            self.tokens,
            shape[2] as usize,
        ))
    }

    /// Class probabilities from a `[rows, classes]` output.
    pub fn probabilities(
        &self,
        metadata: &ModelMetadata,
        shape: &[i64],
        logits: &[f32],
    ) -> Result<Vec<Vec<f64>>, ModelFailure> {
        tensor_shape(shape, &[Some(self.rows), None], logits)?;
        logits
            .chunks_exact(shape[1] as usize)
            .map(|row| metadata.probabilities(row))
            .collect()
    }

    pub fn validate_offsets(&self, texts: &[&str]) -> Result<(), ModelFailure> {
        for (encoding, text) in self.encodings.iter().zip(texts) {
            let offsets = encoding.get_offsets();
            if offsets.len() != encoding.len()
                || offsets.iter().any(|&(a, b)| text.get(a..b).is_none())
            {
                return Err(ModelFailure::incompatible("tokenizer_invalid_offsets"));
            }
        }
        Ok(())
    }

    /// Entity spans from a `[rows, tokens, labels]` output.
    pub fn entities(
        &self,
        metadata: &ModelMetadata,
        texts: &[&str],
        shape: &[i64],
        logits: &[f32],
    ) -> Result<Vec<super::NerSpans>, ModelFailure> {
        let labels = NER_LABEL_NAMES.len();
        tensor_shape(
            shape,
            &[Some(self.rows), Some(self.tokens), Some(labels)],
            logits,
        )?;
        Ok(self
            .encodings
            .iter()
            .zip(texts)
            .enumerate()
            .map(|(row, (encoding, text))| {
                let offsets = encoding.get_offsets();
                let predicted =
                    metadata.ner_labels(logits, row, self.tokens, labels, offsets.len());
                decode_entities(&predicted, offsets, encoding.get_word_ids(), text)
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokenizer() -> Tokenizer {
        let vocabulary = tokenizers::models::wordlevel::WordLevel::builder()
            .vocab(
                [("[UNK]".into(), 0), ("gate".into(), 7), ("sea".into(), 9)]
                    .into_iter()
                    .collect(),
            )
            .unk_token("[UNK]".into())
            .build()
            .unwrap();
        let mut tokenizer = Tokenizer::new(vocabulary);
        tokenizer.with_pre_tokenizer(Some(tokenizers::pre_tokenizers::whitespace::Whitespace {}));
        tokenizer
    }

    #[test]
    fn rows_are_padded_and_padding_stays_out_of_pooling() {
        let tokenizer = tokenizer();
        let metadata = ModelMetadata::unverified(ModelKind::Embedding);
        let batch = Batch::encode(
            &tokenizer,
            &metadata,
            &["gate sea gate", "sea"],
            false,
            "tokenization_failed",
        )
        .unwrap();
        assert_eq!((batch.rows, batch.tokens), (2, 3));
        assert_eq!(batch.ids, [7, 9, 7, 9, 0, 0]);
        assert_eq!(batch.mask, [1, 1, 1, 1, 0, 0]);
        let data = [1.0, 2.0, 3.0, 4.0, 99.0, 99.0];
        let pooled = batch.pooled(&[2, 3, 1], &data).unwrap();
        assert_eq!(pooled, [[2.0], [4.0]]);
        assert_eq!(
            batch.pooled(&[2, 1, 3], &data).unwrap_err(),
            ModelFailure::incompatible("model_output_shape")
        );
        let pairs = Batch::encode(
            &tokenizer,
            &metadata,
            &[("gate", "sea")],
            true,
            "tokenization_failed",
        )
        .unwrap();
        assert_eq!(pairs.ids, [7, 9]);
        assert_eq!(pairs.type_ids, [0, 1]);
        assert_eq!(
            Batch::encode(&tokenizer, &metadata, &[""], false, "tokenization_failed")
                .err()
                .unwrap(),
            ModelFailure::execution("model_token_or_batch_limit")
        );
    }

    #[test]
    fn ner_uses_real_offsets_per_row_and_checks_the_whole_tensor() {
        let metadata = ModelMetadata::unverified(ModelKind::Ner);
        let texts = ["gate sea", "sea"];
        let mut batch = Batch::encode(
            &tokenizer(),
            &metadata,
            &texts,
            false,
            "tokenization_failed",
        )
        .unwrap();
        batch.validate_offsets(&texts).unwrap();
        let mut logits = [0.0; 36];
        logits[3] = 1.0;
        logits[2 * 9 + 7] = 1.0;
        logits[3 * 9 + 3] = 99.0;
        let shape = [2, 2, 9];
        assert_eq!(
            batch.entities(&metadata, &texts, &shape, &logits).unwrap(),
            [
                vec![("gate".into(), "PER".into(), 0, 4)],
                vec![("sea".into(), "LOC".into(), 0, 3)]
            ]
        );
        logits[3 * 9 + 3] = f32::NAN;
        assert_eq!(
            batch
                .entities(&metadata, &texts, &shape, &logits)
                .unwrap_err(),
            ModelFailure::incompatible("model_output_values")
        );
        batch.encodings[1].get_offsets_mut()[0] = (0, 4);
        assert_eq!(
            batch.validate_offsets(&texts).unwrap_err(),
            ModelFailure::incompatible("tokenizer_invalid_offsets")
        );
    }
}
