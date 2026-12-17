//! Parses scenes with a Narrative Graph `ud` model for the rules that read grammar outside English.
use super::{Manuscript, ParsedWord, context::primary_language};
use narrative_graph::ud::UdModel;
use std::collections::HashMap;

/// Fills in the parse of scenes that have none. Holds one model and the parses of the scenes it
/// last saw, so a scene whose text is unchanged is not parsed again.
pub struct SceneParser {
    model: UdModel,
    language: String,
    last: HashMap<String, (String, Vec<ParsedWord>)>,
}

impl SceneParser {
    pub fn new(model: UdModel) -> Self {
        let language = primary_language(model.language()).to_ascii_lowercase();
        Self {
            model,
            language,
            last: HashMap::new(),
        }
    }

    /// The primary language subtag of the model, such as `es`.
    pub fn language(&self) -> &str {
        &self.language
    }

    /// Whether the model reads prose tagged `language`; English is read without a parse.
    pub fn reads(&self, language: &str) -> bool {
        primary_language(language).eq_ignore_ascii_case(&self.language)
            && !self.language.eq_ignore_ascii_case("en")
    }

    /// Parses each scene of `manuscript` that has no words, when the manuscript is in the model's
    /// language. A scene the model cannot parse keeps no words and is reported as unparsed.
    /// Returns how many scenes were parsed anew.
    pub fn fill(&mut self, manuscript: &mut Manuscript) -> usize {
        if !self.reads(&manuscript.configuration.language) {
            return 0;
        }
        let mut seen = HashMap::with_capacity(manuscript.scenes.len());
        let mut pending = Vec::new();
        for (i, scene) in manuscript.scenes.iter_mut().enumerate() {
            if !scene.words.is_empty() || scene.text.trim().is_empty() {
                continue;
            }
            match self.last.remove(&scene.id) {
                Some((text, words)) if text == scene.text => {
                    scene.words.clone_from(&words);
                    seen.insert(scene.id.clone(), (text, words));
                }
                _ => pending.push(i),
            }
        }
        let texts: Vec<&str> = pending
            .iter()
            .map(|&i| manuscript.scenes[i].text.as_str())
            .collect();
        let parses = self.parse_all(&texts);
        for (&i, words) in pending.iter().zip(parses) {
            let scene = &mut manuscript.scenes[i];
            scene.words.clone_from(&words);
            seen.insert(scene.id.clone(), (scene.text.clone(), words));
        }
        self.last = seen;
        pending.len()
    }

    /// Parses `texts` on as many threads as the machine offers, dealing them out in turn.
    fn parse_all(&self, texts: &[&str]) -> Vec<Vec<ParsedWord>> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let threads = std::thread::available_parallelism()
                .map_or(1, usize::from)
                .min(texts.len());
            if threads > 1 {
                let parts: Vec<Vec<Vec<ParsedWord>>> = std::thread::scope(|scope| {
                    let handles: Vec<_> = (0..threads)
                        .map(|t| {
                            scope.spawn(move || {
                                texts
                                    .iter()
                                    .skip(t)
                                    .step_by(threads)
                                    .map(|text| self.parse(text))
                                    .collect()
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
                        .collect()
                });
                let mut out = vec![Vec::new(); texts.len()];
                for (t, part) in parts.into_iter().enumerate() {
                    for (k, words) in part.into_iter().enumerate() {
                        out[t + k * threads] = words;
                    }
                }
                return out;
            }
        }
        texts.iter().map(|text| self.parse(text)).collect()
    }

    fn parse(&self, text: &str) -> Vec<ParsedWord> {
        let Ok(words) = self.model.parse(text) else {
            return Vec::new();
        };
        let words: Vec<ParsedWord> = words
            .into_iter()
            .map(|w| ParsedWord {
                span: w.span,
                lemma: w.lemma,
                upos: w.upos,
                feats: w.feats,
                head: w.head,
                deprel: w.deprel,
            })
            .collect();
        if super::words_fit(text, &words) {
            words
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manuscript::{Configuration, Scene};
    use narrative_graph::ud::{TrainingOptions, read_conllu};

    const TREEBANK: &str = "# text = Salí de casa.\n\
        1\tSalí\tsalir\tVERB\t_\tMood=Ind|Number=Sing|Person=1|Tense=Past|VerbForm=Fin\t0\troot\t_\t_\n\
        2\tde\tde\tADP\t_\t_\t3\tcase\t_\t_\n\
        3\tcasa\tcasa\tNOUN\t_\tGender=Fem|Number=Sing\t1\tobl\t_\tSpaceAfter=No\n\
        4\t.\t.\tPUNCT\t_\t_\t1\tpunct\t_\t_\n\
        \n\
        # text = Ella vio el perro.\n\
        1\tElla\tél\tPRON\t_\tGender=Fem|Number=Sing|Person=3|PronType=Prs\t2\tnsubj\t_\t_\n\
        2\tvio\tver\tVERB\t_\tMood=Ind|Number=Sing|Person=3|Tense=Past|VerbForm=Fin\t0\troot\t_\t_\n\
        3\tel\tel\tDET\t_\tGender=Masc|Number=Sing\t4\tdet\t_\t_\n\
        4\tperro\tperro\tNOUN\t_\tGender=Masc|Number=Sing\t2\tobj\t_\tSpaceAfter=No\n\
        5\t.\t.\tPUNCT\t_\t_\t2\tpunct\t_\t_\n";

    #[test]
    fn scenes_are_parsed_once_in_the_models_language_and_supplied_parses_are_kept() {
        let model = UdModel::train(
            "es",
            "test",
            &read_conllu(TREEBANK),
            TrainingOptions::default(),
        );
        let mut parser = SceneParser::new(model);
        let supplied = ParsedWord {
            span: [0, 4],
            lemma: "salir".into(),
            upos: "VERB".into(),
            feats: "_".into(),
            head: None,
            deprel: "root".into(),
        };
        let mut given = Scene::new("given", "Salí.");
        given.words = vec![supplied.clone()];
        let mut m = Manuscript {
            document_id: "libro".into(),
            scenes: vec![
                Scene::new("a", "Salí de casa."),
                Scene::new("b", "Ella vio el perro."),
                Scene::new("empty", "  "),
                given,
            ],
            known_characters: Vec::new(),
            configuration: Configuration {
                language: "es-MX".into(),
                ..Configuration::default()
            },
        };
        let fresh = m.clone();
        assert_eq!(parser.fill(&mut m), 2);
        let forms: Vec<_> = m.scenes[1]
            .words
            .iter()
            .map(|w| &m.scenes[1].text[w.span[0]..w.span[1]])
            .collect();
        assert_eq!(forms, ["Ella", "vio", "el", "perro", "."]);
        assert_eq!(m.scenes[1].words[1].head, None);
        assert!(m.scenes[2].words.is_empty());
        assert_eq!(m.scenes[3].words, [supplied]);
        // Only the scene whose text changed is parsed again.
        let mut next = fresh.clone();
        next.scenes[0].text = "Ella salí de casa.".into();
        assert_eq!(parser.fill(&mut next), 1);
        assert_eq!(next.scenes[1].words, m.scenes[1].words);
        let mut other = fresh;
        other.configuration.language = "pt".into();
        assert_eq!(parser.fill(&mut other), 0);
        assert!(other.scenes[0].words.is_empty());
    }
}
