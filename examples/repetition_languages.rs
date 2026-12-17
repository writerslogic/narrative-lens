//! Scores `NL-GRAMMAR-REPETITION` on novels in languages other than English: the doubled words it
//! reports in the books as written, and how many of the words `plant_repetitions.py` typed twice
//! it finds.
//!
//! The corpus comes from `benchmarks/narrator-languages/prepare.py` and `plant_repetitions.py`,
//! parsed by `narrative-graph-ud parse --json` into `DATA_DIR/parsed/<language>.jsonl` and
//! `DATA_DIR/parsed/planted-<language>.jsonl`.
//!
//! usage: cargo run --release [--features ud] --example repetition_languages -- [--models DIR]
//! BOOKS_JSON DATA_DIR [LANGUAGE...]
use std::collections::BTreeMap;
use std::path::Path;

use narrative_lens::manuscript::{
    Configuration, Manuscript, ParsedWord, Scene, analyze_manuscript,
};
use serde_json::Value;

const RULE: &str = "NL-GRAMMAR-REPETITION";

#[cfg(feature = "ud")]
type Parser = narrative_lens::manuscript::SceneParser;
#[cfg(not(feature = "ud"))]
type Parser = std::convert::Infallible;

/// With `--models DIR`, Lens parses the scenes itself with `DIR/<language>.ngud` in place of the
/// corpus parses, which should leave the reports unchanged.
fn parser(models: Option<&str>, language: &str) -> Option<Parser> {
    let dir = models?;
    #[cfg(feature = "ud")]
    {
        let bytes =
            std::fs::read(Path::new(dir).join(format!("{language}.ngud"))).expect("parser model");
        Some(Parser::new(
            narrative_graph::ud::UdModel::from_bytes(&bytes).expect("parser model"),
        ))
    }
    #[cfg(not(feature = "ud"))]
    panic!("--models {dir} for {language} needs the ud feature")
}

fn reparse(parser: Option<&mut Parser>, language: &str, scenes: Vec<Scene>) -> Vec<Scene> {
    #[cfg(feature = "ud")]
    if let Some(parser) = parser {
        let mut scenes = scenes;
        for scene in &mut scenes {
            scene.words.clear();
        }
        let mut m = Manuscript {
            document_id: "book".into(),
            scenes,
            known_characters: Vec::new(),
            configuration: Configuration {
                language: language.into(),
                ..Configuration::default()
            },
        };
        parser.fill(&mut m);
        return m.scenes;
    }
    #[cfg(not(feature = "ud"))]
    let _ = (parser, language);
    scenes
}

/// Takes `--models DIR` from the front of the arguments.
fn models(args: &mut Vec<String>) -> Option<String> {
    (args.first().map(String::as_str) == Some("--models") && args.len() > 1).then(|| {
        args.remove(0);
        args.remove(0)
    })
}

/// Each scene of one book, with the file it came from.
fn book(
    language: &str,
    id: &str,
    kind: &str,
    data: &Path,
    parses: &mut BTreeMap<String, Vec<ParsedWord>>,
) -> Vec<(String, Scene)> {
    let dir = format!("{kind}/{language}/{id}");
    let mut files: Vec<_> = std::fs::read_dir(data.join(&dir))
        .expect("pieces")
        .map(|e| e.expect("entry").file_name().into_string().expect("name"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|file| {
            let key = format!("{dir}/{file}");
            let mut scene = Scene::new(
                format!("{id}-{}", file.trim_end_matches(".txt")),
                std::fs::read_to_string(data.join(&key)).expect("piece"),
            );
            scene.words = parses.remove(&key).unwrap_or_default();
            (key, scene)
        })
        .collect()
}

fn parses(data: &Path, name: &str) -> BTreeMap<String, Vec<ParsedWord>> {
    let parsed = std::fs::read_to_string(data.join("parsed").join(name)).expect("parsed corpus");
    parsed
        .lines()
        .map(|line| {
            let mut line: Value = serde_json::from_str(line).expect("parse line");
            let file = line["file"].as_str().expect("file").to_owned();
            let words = serde_json::from_value(line["words"].take()).expect("parsed words");
            (file, words)
        })
        .collect()
}

/// [`reparse`] for scenes kept with the file they came from.
fn reparsed(
    parser: Option<&mut Parser>,
    language: &str,
    scenes: Vec<(String, Scene)>,
) -> Vec<(String, Scene)> {
    let (keys, scenes): (Vec<_>, Vec<_>) = scenes.into_iter().unzip();
    keys.into_iter()
        .zip(reparse(parser, language, scenes))
        .collect()
}

/// Byte offsets of the reports in each scene.
fn reports(language: &str, scenes: Vec<Scene>) -> BTreeMap<String, Vec<(usize, usize)>> {
    let report = analyze_manuscript(&Manuscript {
        document_id: "book".into(),
        scenes,
        known_characters: Vec::new(),
        configuration: Configuration {
            language: language.into(),
            rules: Some([RULE.into()].into()),
            ..Configuration::default()
        },
    })
    .expect("analysis");
    let mut out = BTreeMap::<String, Vec<_>>::new();
    for f in report.findings.iter().filter(|f| f.rule_id == RULE) {
        let e = &f.evidence[0];
        out.entry(e.scene_id.clone())
            .or_default()
            .push((e.range.byte_start, e.range.byte_end));
    }
    out
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let models = models(&mut args);
    let [books, data, languages @ ..] = args.as_slice() else {
        panic!("usage: repetition_languages [--models DIR] BOOKS_JSON DATA_DIR [LANGUAGE...]");
    };
    let data = Path::new(data);
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(books).expect("books")).expect("json");
    let planted: BTreeMap<String, usize> =
        serde_json::from_str(&std::fs::read_to_string(data.join("planted.json")).expect("planted"))
            .expect("planted json");
    for (language, kinds) in manifest.as_object().expect("languages") {
        if !languages.is_empty() && !languages.contains(language) {
            continue;
        }
        let mut written = parses(data, &format!("{language}.jsonl"));
        let mut typed = parses(data, &format!("planted-{language}.jsonl"));
        let mut parser = parser(models.as_deref(), language);
        let (mut scenes, mut reported, mut plants, mut found, mut beside) = (0, 0, 0, 0, 0);
        for kind in ["first", "third"] {
            for id in kinds[kind].as_object().expect("books").keys() {
                let book_scenes = reparsed(
                    parser.as_mut(),
                    language,
                    book(language, id, "pieces", data, &mut written),
                );
                scenes += book_scenes.len();
                let texts: BTreeMap<_, _> = book_scenes
                    .iter()
                    .map(|(_, s)| (s.id.clone(), s.text.clone()))
                    .collect();
                for (scene, spans) in
                    reports(language, book_scenes.into_iter().map(|(_, s)| s).collect())
                {
                    for (start, end) in spans {
                        reported += 1;
                        let text = &texts[&scene];
                        let from = (0..=start.saturating_sub(40))
                            .rev()
                            .find(|&i| text.is_char_boundary(i))
                            .unwrap_or(0);
                        let to = ((end + 40).min(text.len())..=text.len())
                            .find(|&i| text.is_char_boundary(i))
                            .unwrap_or(text.len());
                        println!("{language} report {scene}: {:?}", &text[from..to]);
                    }
                }
                let planted_scenes = reparsed(
                    parser.as_mut(),
                    language,
                    book(language, id, "planted", data, &mut typed),
                );
                let at: BTreeMap<_, _> = planted_scenes
                    .iter()
                    .filter_map(|(key, s)| planted.get(key).map(|&o| (s.id.clone(), o)))
                    .collect();
                // Only function words are judged; count the plants that are one.
                let function = |s: &Scene, o: usize| {
                    s.words
                        .iter()
                        .find(|w| w.span[0] <= o && o < w.span[1])
                        .is_some_and(|w| {
                            matches!(
                                w.upos.as_str(),
                                "DET" | "ADP" | "CCONJ" | "SCONJ" | "AUX" | "PART"
                            ) || w.upos == "PRON" && !w.feats.contains("PronType=Prs")
                        })
                };
                let at: BTreeMap<_, _> = planted_scenes
                    .iter()
                    .filter(|(_, s)| at.get(&s.id).is_some_and(|&o| function(s, o)))
                    .map(|(_, s)| (s.id.clone(), at[&s.id]))
                    .collect();
                plants += at.len();
                for (scene, spans) in reports(
                    language,
                    planted_scenes.into_iter().map(|(_, s)| s).collect(),
                ) {
                    for (start, end) in spans {
                        if at.get(&scene).is_some_and(|&o| start <= o && o < end) {
                            found += 1;
                        } else {
                            beside += 1;
                        }
                    }
                }
            }
        }
        println!(
            "{language}: {scenes} scenes, {reported} reports as written; {found} of {plants} planted \
             function words found, {beside} other reports in the planted copies"
        );
    }
}
