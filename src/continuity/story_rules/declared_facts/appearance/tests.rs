use super::*;

fn mara(sentence: &str) -> Option<(Feature, Colour)> {
    let start = sentence.find("Mara").unwrap();
    stated(sentence, &(start..start + 4), start == 0)
}

#[test]
fn a_plain_statement_gives_the_named_characters_colour() {
    use Colour::*;
    for (sentence, feature, colour) in [
        ("Mara's blue eyes followed him.", Feature::Eyes, Blue),
        ("He saw Mara’s dark brown eyes.", Feature::Eyes, Brown),
        ("Mara's eyes were a deep green.", Feature::Eyes, Green),
        ("Mara had long black hair.", Feature::Hair, Black),
        ("Mara opened her hazel eyes.", Feature::Eyes, Hazel),
        ("Mara tossed her red hair.", Feature::Hair, Red),
        ("He turned to blue-eyed Mara.", Feature::Eyes, Blue),
    ] {
        assert_eq!(mara(sentence), Some((feature, colour)), "{sentence}");
    }
}

#[test]
fn anything_less_than_a_plain_statement_gives_nothing() {
    for sentence in [
        "Mara met her green eyes.",
        "Mara looked into his blue eyes.",
        "Mara's sister's blue eyes followed him.",
        "Mara's mother had blue eyes.",
        "Mara's eyes were green with envy.",
        "Mara's eyes were not blue.",
        "Mara's eyes were blue in the neon light.",
        "Mara's blue-green eyes followed him.",
        "Mara's one blue eye watered.",
        "Mara had blue eyes as a child.",
        "Mara had blond hair then.",
        "Mara had blue paint near her eyes.",
        "Mara's light brown hair fell.",
        "Mara had a sister with blue eyes.",
        "Mara's blue dress matched her eyes.",
        "The girl with blue eyes was Mara.",
        "He knew the blue-eyed Mara's brother.",
        "A blue-green-eyed Mara watched.",
        "Mara smiled at the captain, his blue eyes bright.",
        "Mara kissed her, her blue eyes closed.",
        "Mara loved her blue eyes.",
        "Mara followed Tom, his blue eyes on the road.",
        "Mara was a woman with a doll with black hair.",
        "Mara was a collector of dolls with black hair.",
        "Mara was a nurse to a boy with blue eyes.",
        "Mara was a girl with black hair.",
        "Mara waited, her blue eyes like grey stones.",
    ] {
        assert_eq!(mara(sentence), None, "{sentence}");
    }
}

#[test]
fn a_sheet_value_counts_only_when_it_names_one_settled_colour() {
    let eyes = |value| recorded(Feature::Eyes, value);
    assert_eq!(eyes("Grey"), Some(Colour::Grey));
    assert_eq!(eyes("dark brown, deep-set"), Some(Colour::Brown));
    for open in [
        "",
        "blue-green",
        "one blue, one brown",
        "Sharp",
        "violet",
        "brown (contacts)",
    ] {
        assert_eq!(eyes(open), None, "{open}");
    }
    let hair = |value| recorded(Feature::Hair, value);
    assert_eq!(hair("Long, black"), Some(Colour::Black));
    for open in [
        "dyed red",
        "light brown",
        "dark blonde",
        "brown with red streaks",
        "white",
    ] {
        assert_eq!(hair(open), None, "{open}");
    }
}

#[test]
fn neighbouring_shades_never_disagree() {
    use Colour::*;
    assert!(differ(Blue, Brown) && differ(Brown, Blue) && differ(Black, Blond));
    for (a, b) in [
        (Blue, Grey),
        (Green, Grey),
        (Green, Hazel),
        (Brown, Hazel),
        (Brown, Black),
        (Brown, Red),
    ] {
        assert!(!differ(a, b) && !differ(b, a), "{a:?} {b:?}");
    }
}
