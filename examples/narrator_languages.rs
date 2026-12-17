//! Scores `NL-VOICE-NARRATOR` on novels in languages other than English: the reports it makes on
//! the books as written, and how many scenes from a book told in the other person it finds when
//! one is placed in the middle of each book.
//!
//! The corpus comes from `benchmarks/narrator-languages/prepare.py`, parsed by Narrative Graph's
//! `narrative-graph-ud parse --json` into `DATA_DIR/parsed/<language>.jsonl`.
//!
//! usage: cargo run --release [--features ud] --example narrator_languages -- [--models DIR]
//! BOOKS_JSON DATA_DIR [LANGUAGE...]
use std::collections::BTreeMap;
use std::path::Path;

use narrative_lens::manuscript::{
    Configuration, Manuscript, ParsedWord, Report, Scene, Scope, analyze_manuscript,
};
use serde_json::Value;

const RULE: &str = "NL-VOICE-NARRATOR";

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

struct Book {
    id: String,
    first_person: bool,
    scenes: Vec<Scene>,
}

fn analyze(language: &str, scenes: Vec<Scene>) -> Report {
    analyze_manuscript(&Manuscript {
        document_id: "book".into(),
        scenes,
        known_characters: Vec::new(),
        configuration: Configuration {
            language: language.into(),
            rules: Some([RULE.into()].into()),
            ..Configuration::default()
        },
    })
    .expect("analysis")
}

fn reported(report: &Report) -> Vec<&str> {
    report
        .findings
        .iter()
        .filter(|f| f.rule_id == RULE)
        .filter_map(|f| match &f.scope {
            Scope::Scene { scene_id } => Some(scene_id.as_str()),
            _ => None,
        })
        .collect()
}

fn judged(report: &Report) -> bool {
    report
        .coverage
        .iter()
        .any(|c| c.analyzer == "voice" && c.analyzed_units > 0)
}

fn load(language: &str, kinds: &Value, data: &Path, mut parser: Option<&mut Parser>) -> Vec<Book> {
    let parsed = std::fs::read_to_string(data.join("parsed").join(format!("{language}.jsonl")))
        .expect("parsed corpus");
    let mut parses = BTreeMap::new();
    for line in parsed.lines() {
        let mut line: Value = serde_json::from_str(line).expect("parse line");
        let file = line["file"].as_str().expect("file").to_owned();
        let words: Vec<ParsedWord> =
            serde_json::from_value(line["words"].take()).expect("parsed words");
        parses.insert(file, words);
    }
    let mut books = Vec::new();
    for (kind, first_person) in [("first", true), ("third", false)] {
        for id in kinds[kind].as_object().expect("books").keys() {
            let dir = format!("pieces/{language}/{id}");
            let mut files: Vec<_> = std::fs::read_dir(data.join(&dir))
                .expect("pieces")
                .map(|e| e.expect("entry").file_name().into_string().expect("name"))
                .collect();
            files.sort();
            let scenes = files
                .iter()
                .map(|file| {
                    let key = format!("{dir}/{file}");
                    let mut scene = Scene::new(
                        format!("{id}-{}", file.trim_end_matches(".txt")),
                        std::fs::read_to_string(data.join(&key)).expect("piece"),
                    );
                    scene.words = parses.remove(&key).unwrap_or_default();
                    scene
                })
                .collect();
            let scenes = reparse(parser.as_deref_mut(), language, scenes);
            books.push(Book {
                id: id.clone(),
                first_person,
                scenes,
            });
        }
    }
    books
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let models = models(&mut args);
    let [books, data, languages @ ..] = args.as_slice() else {
        panic!("usage: narrator_languages [--models DIR] BOOKS_JSON DATA_DIR [LANGUAGE...]");
    };
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(books).expect("books")).expect("json");
    for (language, kinds) in manifest.as_object().expect("languages") {
        if !languages.is_empty() && !languages.contains(language) {
            continue;
        }
        let mut parser = parser(models.as_deref(), language);
        let books = load(language, kinds, Path::new(data), parser.as_mut());
        let (mut scenes, mut judged_books, mut reports) = (0, 0, 0);
        for book in &books {
            scenes += book.scenes.len();
            let report = analyze(language, book.scenes.clone());
            judged_books += usize::from(judged(&report));
            for scene in reported(&report) {
                reports += 1;
                let person = if book.first_person { "first" } else { "third" };
                println!("{language} report {} ({person}): {scene}", book.id);
            }
        }
        // One scene from the middle of a book told the other way, in the middle of each book.
        let (mut planted, mut found, mut stray) = ([0; 2], [0; 2], 0);
        let donors: [Vec<&Book>; 2] =
            [true, false].map(|first| books.iter().filter(|b| b.first_person == first).collect());
        for (index, book) in books.iter().enumerate() {
            let pool = &donors[usize::from(book.first_person)];
            let donor = pool[index % pool.len()];
            let mut scene = donor.scenes[donor.scenes.len() / 2].clone();
            scene.id = "planted".into();
            let mut scenes = book.scenes.clone();
            scenes.insert(scenes.len() / 2, scene);
            let report = analyze(language, scenes);
            let kind = usize::from(!book.first_person);
            planted[kind] += 1;
            let ids = reported(&report);
            found[kind] += usize::from(ids.contains(&"planted"));
            stray += ids.iter().filter(|&&id| id != "planted").count();
        }
        println!(
            "{language}: {} books, {scenes} scenes, {judged_books} judged, {reports} reports as written; \
             planted third-person scenes found in {}/{} first-person books, first-person in {}/{} \
             third-person books; {stray} other reports beside them",
            books.len(),
            found[0],
            planted[0],
            found[1],
            planted[1],
        );
    }
}
