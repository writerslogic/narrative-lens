// is_multiple_of is newer than the 1.89 MSRV.
#![allow(clippy::manual_is_multiple_of)]

use narrative_lens::structure::foreshadow::analyze_foreshadowing;
use std::time::Instant;

const INVENTED: &[&str] = &[
    "zorvak", "quillen", "marblet", "dunwick", "ostrava", "pellum", "tarnish", "velkor", "brindle",
    "casket", "drumlin", "elmora", "fennick", "gorsel", "hobbin", "ivelle", "jorrum", "kestrin",
    "lumbar", "mordane", "nettle", "oriel", "plinth", "quorra",
];
const CUES: &[&str] = &[
    "noticed",
    "stared",
    "glint",
    "strange",
    "blood",
    "gasped",
    "panic",
    "knife",
    "used",
    "opened",
    "shattered",
    "seized",
    "the",
    "old",
    "hidden",
    "little",
    "did",
    "know",
    "and",
    "walked",
    "door",
    "light",
];

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
}

fn corpus(scenes: usize, tokens: usize, seed: u64) -> Vec<Vec<String>> {
    let mut rng = Lcg(seed);
    (0..scenes)
        .map(|_| {
            (0..tokens)
                .map(|_| {
                    let r = rng.next();
                    let mut w = if r % 3 == 0 {
                        CUES[rng.next() % CUES.len()].to_string()
                    } else {
                        INVENTED[rng.next() % INVENTED.len()].to_string()
                    };
                    if rng.next() % 11 == 0 {
                        w = w.to_uppercase();
                    } else if rng.next() % 13 == 0 {
                        w = format!("{}{}", &w[..1].to_uppercase(), &w[1..]);
                    }
                    w
                })
                .collect()
        })
        .collect()
}

#[test]
fn foreshadowing_output_matches_golden() {
    let mut cases = Vec::new();
    for (scenes, tokens, seed) in [
        (12usize, 300usize, 7u64),
        (7, 120, 11),
        (30, 80, 23),
        (3, 40, 5),
    ] {
        let out = analyze_foreshadowing(corpus(scenes, tokens, seed), scenes);
        cases.push(serde_json::to_value(out).unwrap());
    }
    let actual = serde_json::to_string_pretty(&cases).unwrap();
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/foreshadow-golden.json"
    );
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(path, &actual).unwrap();
    }
    let golden = std::fs::read_to_string(path).unwrap();
    assert!(
        cases
            .iter()
            .any(|c| c.as_array().is_some_and(|a| a.len() > 5)),
        "corpus must produce many findings"
    );
    assert_eq!(golden.trim_end(), actual);
}

fn alpha_word(mut n: usize) -> String {
    let mut w = String::from("zq");
    loop {
        w.push((b'a' + (n % 26) as u8) as char);
        n /= 26;
        if n == 0 {
            return w;
        }
    }
}

#[test]
#[ignore = "timing probe"]
fn foreshadowing_large_scene_is_bounded() {
    let mut scenes = corpus(9, 200, 3);
    // setup and payoff scenes of 180k tokens over 15k distinct words
    let big = |seed: u64| -> Vec<String> {
        let mut rng = Lcg(seed);
        (0..180_000)
            .map(|_| {
                let r = rng.next() % 15_000;
                if r % 7 == 0 {
                    "noticed".to_string()
                } else {
                    alpha_word(r)
                }
            })
            .collect()
    };
    scenes[0] = big(99);
    scenes[8] = big(100);
    let start = Instant::now();
    let out = analyze_foreshadowing(scenes, 9);
    let elapsed = start.elapsed();
    eprintln!("candidates={} elapsed={:?}", out.len(), elapsed);
    assert!(elapsed.as_secs() < 60);
}
