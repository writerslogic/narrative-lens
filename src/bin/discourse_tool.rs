//! Development tool for the discourse-mode classifier (not shipped in the crate).
//!
//!   discourse-tool sample CORPUS_DIR OUT.jsonl PER_BOOK
//!   discourse-tool embed ITEMS.jsonl MODEL_ROOT OUT.jsonl
//!   discourse-tool lexical ITEMS.jsonl CORPUS_DIR OUT.jsonl
//!
//! `sample` draws sentences uniformly from every paragraph of each `*.txt` book
//! with a fixed seed, using the crate's own sentence splitter so training units
//! match what the runtime classifies. `embed` writes the embedding of each
//! sentence and of the sentence before it, through the crate's own backend, so
//! fitted weights see exactly the vectors the runtime will produce.

use std::fs;
use std::io::Write;

use narrative_lens::onnx::{self, checked};
use narrative_lens::substrate::utils::sentence_spans;
use serde_json::{Value, json};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

fn body(text: &str) -> &str {
    let start = text
        .find("*** START OF")
        .and_then(|i| text[i..].find('\n').map(|n| i + n + 1))
        .unwrap_or(0);
    let end = text[start..]
        .find("*** END OF")
        .map_or(text.len(), |i| start + i);
    &text[start..end]
}

fn paragraphs(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n")
        .split("\n\n")
        .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|p| {
            let words = p.split_whitespace().count();
            let letters = p.chars().filter(|c| c.is_alphabetic()).count();
            let upper = p.chars().filter(|c| c.is_uppercase()).count();
            words >= 6 && letters > 0 && upper * 2 < letters && !p.starts_with('[')
        })
        .collect()
}

fn sample(corpus: &str, out: &str, per_book: usize) {
    let mut books: Vec<_> = fs::read_dir(corpus)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension().is_some_and(|x| x == "txt")
                && p.file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.chars().all(|c| c.is_ascii_digit()))
        })
        .collect();
    books.sort();
    let mut file = fs::File::create(out).unwrap();
    for path in books {
        let book = path.file_stem().unwrap().to_str().unwrap().to_string();
        let raw = fs::read_to_string(&path).unwrap();
        let paras = paragraphs(body(&raw));
        let mut units = Vec::new();
        for (pi, para) in paras.iter().enumerate() {
            let spans = sentence_spans(para);
            for (si, &(a, b)) in spans.iter().enumerate() {
                let words = para[a..b].split_whitespace().count();
                if (4..=80).contains(&words) {
                    units.push((pi, si));
                }
            }
        }
        let mut rng = Rng(book.parse::<u64>().unwrap() ^ 0xd15c_0025);
        for i in (1..units.len()).rev() {
            units.swap(i, (rng.next() % (i as u64 + 1)) as usize);
        }
        units.truncate(per_book);
        units.sort();
        for (pi, si) in units {
            let para = &paras[pi];
            let spans = sentence_spans(para);
            let at = |k: usize| para[spans[k].0..spans[k].1].to_string();
            let prev = if si > 0 {
                at(si - 1)
            } else if pi > 0 {
                let p = &paras[pi - 1];
                sentence_spans(p)
                    .last()
                    .map_or(String::new(), |&(a, b)| p[a..b].to_string())
            } else {
                String::new()
            };
            let next = if si + 1 < spans.len() {
                at(si + 1)
            } else {
                String::new()
            };
            let item = json!({
                "id": format!("{book}-{pi}-{si}"),
                "book": book,
                "prev": prev,
                "text": at(si),
                "next": next,
            });
            writeln!(file, "{item}").unwrap();
        }
    }
}

fn embed(items: &str, model_root: &str, out: &str) {
    onnx::set_sbert_model_directory(model_root);
    let rows: Vec<Value> = fs::read_to_string(items)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let mut file = fs::File::create(out).unwrap();
    for chunk in rows.chunks(32) {
        let mut texts = Vec::new();
        for row in chunk {
            texts.push(row["text"].as_str().unwrap());
            let prev = row["prev"].as_str().unwrap();
            texts.push(if prev.is_empty() { "." } else { prev });
        }
        let vectors = checked::embeddings(onnx::backend(), &texts).expect("embedding model");
        for (row, pair) in chunk.iter().zip(vectors.chunks(2)) {
            writeln!(
                file,
                "{}",
                json!({"id": row["id"], "e": pair[0], "p": pair[1]})
            )
            .unwrap();
        }
    }
}

fn lexical(items: &str, corpus: &str, out: &str) {
    use narrative_lens::craft::discourse_mode::classify_sentences;
    let mut books: std::collections::HashMap<String, Vec<String>> = Default::default();
    let mut file = fs::File::create(out).unwrap();
    for line in fs::read_to_string(items).unwrap().lines() {
        let row: Value = serde_json::from_str(line).unwrap();
        let id: Vec<&str> = row["id"].as_str().unwrap().split('-').collect();
        let paras = books.entry(id[0].to_string()).or_insert_with(|| {
            let raw = fs::read_to_string(format!("{corpus}/{}.txt", id[0])).unwrap();
            paragraphs(body(&raw))
        });
        let para = &paras[id[1].parse::<usize>().unwrap()];
        let sentence = &classify_sentences(para).unwrap()[id[2].parse::<usize>().unwrap()];
        assert_eq!(
            &para[sentence.range.byte_start..sentence.range.byte_end],
            row["text"].as_str().unwrap()
        );
        let mode = sentence.mode.map(|m| serde_json::to_value(m).unwrap());
        writeln!(
            file,
            "{}",
            json!({"id": row["id"], "mode": mode, "quoted": sentence.quoted_share, "shares": sentence.shares})
        )
        .unwrap();
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("sample") => sample(&args[2], &args[3], args[4].parse().unwrap()),
        Some("embed") => embed(&args[2], &args[3], &args[4]),
        Some("lexical") => lexical(&args[2], &args[3], &args[4]),
        _ => eprintln!("usage: discourse-tool sample|embed|lexical ..."),
    }
}
