use super::{Anchor, Passage, StateReport};

#[derive(Default)]
pub(super) struct Clock<'a> {
    opening: Option<Anchor<'a>>,
    flagged: bool,
}

impl<'a> Clock<'a> {
    pub(super) fn observe(&mut self, p: &Passage<'a, '_>, out: &mut StateReport) {
        if p.index == 0 {
            self.flagged = false;
            if p.narrated
                && let Some(before) = self.opening
                && let (Some(from), Some(to)) = (before.day, p.anchor.day)
                && let Some((days, cue)) = claimed_gap(p)
                && from.checked_add(days) != Some(to)
            {
                out.emit(
                    "relative_time_conflict",
                    format!("{}:{}", before.id, p.anchor.id),
                    vec![cue],
                    &[before, p.anchor],
                );
            }
            self.opening = p.narrated.then_some(p.anchor);
        }

        if p.index < 2
            && p.narrated
            && !self.flagged
            && !out.truncated
            && let Some(minute) = p.minute
            && !p.has(ELSEWHERE)
            && let Some(word) = conflicting_part(p, minute)
        {
            let clock = format!("{:02}:{:02}", minute / 60, minute % 60);
            out.emit(
                "time_of_day_conflict",
                format!("{}:{word}", p.anchor.id),
                vec![word.to_owned(), clock],
                &[p.anchor],
            );
            self.flagged = true;
        }
    }
}

const PARTS: &[(&str, u16, u16)] = &[
    ("dawn", 4, 8),
    ("sunrise", 4, 8),
    ("daybreak", 4, 8),
    ("morning", 5, 12),
    ("noon", 11, 14),
    ("midday", 11, 14),
    ("afternoon", 12, 18),
    ("dusk", 16, 22),
    ("sunset", 16, 22),
    ("twilight", 16, 22),
    ("evening", 16, 23),
    ("nightfall", 17, 23),
    ("midnight", 22, 2),
    ("moonlight", 18, 6),
    ("moonlit", 18, 6),
];

const ELSEWHERE: &[&str] = &[
    "yesterday",
    "tomorrow",
    "last",
    "next",
    "until",
    "since",
    "remembered",
    "recalled",
    "dreamed",
    "dreamt",
    "would",
    "could",
    "might",
    "if",
    "before",
    "after",
    "every",
    "each",
];

fn conflicting_part(p: &Passage<'_, '_>, minute: u16) -> Option<&'static str> {
    p.words.iter().find_map(|&span| {
        let text = p.word(span);
        let &(word, start, end) = PARTS.iter().find(|(w, ..)| text.eq_ignore_ascii_case(w))?;
        // Include an hour on either side, wrapping the inclusive upper bound at midnight.
        let from = (start - 1) * 60;
        let to = (end + 1) % 24 * 60;
        let inside = if from <= to {
            (from..=to).contains(&minute)
        } else {
            minute >= from || minute <= to
        };
        (!inside).then_some(word)
    })
}

fn claimed_gap(p: &Passage<'_, '_>) -> Option<(i64, String)> {
    let cue = p.time?;
    let after = p.anchor.quote.trim_start().strip_prefix(cue)?;
    let lower = cue.to_ascii_lowercase();
    let mut parts = lower.split_whitespace();
    let first = match parts.next()? {
        "the" => parts.next()?,
        first => first,
    };
    let unit = parts.next()?;
    let direction = parts.next();
    if parts.next().is_some() {
        return None;
    }
    if direction.is_none()
        && matches!(first, "next" | "following")
        && matches!(unit, "day" | "morning" | "afternoon" | "evening" | "night")
    {
        return Some((1, format!("{first} {unit}")));
    }

    // A continuation such as "two days before the storm" names a different anchor.
    if !after
        .trim_start()
        .starts_with([',', ';', ':', '.', '!', '?', '…'])
    {
        return None;
    }
    let days = match unit {
        "day" | "days" => 1,
        "week" | "weeks" => 7,
        _ => return None,
    };
    let direction = direction?;
    let sign = match direction {
        "later" => 1,
        "earlier" | "before" => -1,
        _ => return None,
    };
    let gap = sign * days * count(first)?;
    Some((gap, format!("{first} {unit} {direction}")))
}

fn count(word: &str) -> Option<i64> {
    const NUMBERS: &[&str] = &[
        "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
        "twelve", "thirteen", "fourteen",
    ];
    if matches!(word, "a" | "an") {
        return Some(1);
    }
    NUMBERS
        .iter()
        .position(|&number| word == number)
        .map(|index| index as i64 + 1)
        .or_else(|| word.parse().ok().filter(|n| (1..=366).contains(n)))
}
