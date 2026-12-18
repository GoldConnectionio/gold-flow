//! Gold Flow writing rules for English dictation.
//!
//! Fixed rules, no AI: the same words in always give the same text out. They
//! run after the model and Handy's own cleanup, before the end-of-sentence
//! finisher, in this order:
//!
//! 1. Spoken punctuation: "comma", "question mark", "new line" and friends.
//! 2. Self-corrections: "scratch that", "no wait", "Friday, no, Monday".
//! 3. Filler words: um, uh, hmm, ", you know," and a closing "so yeah".
//! 4. Numbered lists: "number one ... number two ..." becomes "1. ...".
//! 5. Tidy: spacing around punctuation and capitals after a sentence end.

use once_cell::sync::Lazy;
use regex::Regex;

/// Marks a sentence end this module wrote, so the next letter gets a capital.
const CAP: char = '\u{1}';
/// Stands in for the dots of short abbreviations (p.m., a.m., U.S.) while the
/// rules run, so no rule mistakes them for punctuation it may swallow.
const ABBR_DOT: char = '\u{2}';

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("Gold Flow rule pattern is valid")
}

/// Always safe to convert: these are almost never said as plain words.
static SPOKEN_ALWAYS: Lazy<Vec<(Regex, String)>> = Lazy::new(|| {
    // Each spoken mark may come wrapped in the model's own punctuation
    // ("you, question mark."), which the rule swallows.
    let wrap = |words: &str| format!(r"(?i)\s*[,;:.]?\s*\b(?:{words})\b[.,;:!?]?");
    vec![
        (re(&wrap("new paragraph")), "\n\n".to_string()),
        (re(&wrap("new line|next line")), "\n".to_string()),
        (re(&wrap("question mark")), format!("?{CAP} ")),
        (
            re(&wrap("exclamation mark|exclamation point")),
            format!("!{CAP} "),
        ),
        (re(&wrap("semicolon|semi colon")), "; ".to_string()),
        (re(&wrap("comma")), ", ".to_string()),
    ]
});

/// "period", "full stop" and "colon" are also ordinary words ("the trial
/// period ends"), so they only count at the very end or before a new sentence
/// (a capital letter or a line break).
static SPOKEN_AT_END: Lazy<Vec<(Regex, String)>> = Lazy::new(|| {
    let wrap = |words: &str| format!(r"\s*[,;:]?\s*\b(?i:{words})\b[.,;:]?(\s*$|\s*\n|\s+[A-Z])");
    vec![
        (re(&wrap("period|full stop")), format!(".{CAP}$1")),
        (re(&wrap("colon")), ":$1".to_string()),
    ]
});

static SCRATCH_THAT: Lazy<Regex> = Lazy::new(|| re(r"(?i)\bscratch that\b[.,!]?"));
static NO_WAIT: Lazy<Regex> = Lazy::new(|| re(r"(?i)[,.]?\s*\bno,? wait\b[,.]?\s*"));
/// "Friday, no, Monday" / "3, no, 4": a capitalized word or a number taken
/// back for another of the same kind.
static NO_SWAP: Lazy<Regex> = Lazy::new(|| {
    re(r"\b([A-Z][a-z]+|\d+(?:[.:]\d+)?),\s*[Nn]o,\s*([A-Z][a-z]+|\d+(?:[.:]\d+)?)\b")
});

static FILLER: Lazy<Regex> =
    Lazy::new(|| re(r"(?i)[,]?\s*\b(?:u+m+|u+h+|uhm|erm|a+h+|eh|hm+)\b[,.]?"));
static YOU_KNOW: Lazy<Regex> = Lazy::new(|| re(r"(?i),\s*you know,"));
static SO_YEAH_END: Lazy<Regex> = Lazy::new(|| re(r"(?i),?\s*\bso yeah\b[.!]?\s*$"));

static LIST_MARK: Lazy<Regex> = Lazy::new(|| {
    re(
        r"(?i)[,.;:]?\s*\bnumber (one|two|three|four|five|six|seven|eight|nine|ten|[1-9]|10)\b[,.:]?\s*",
    )
});

/// "p.m.", "a.m.", "e.g.", "U.S.": single letters each followed by a dot.
static ABBREVIATION: Lazy<Regex> = Lazy::new(|| re(r"\b(?:[A-Za-z]\.){2,}"));

static SPACE_BEFORE_MARK: Lazy<Regex> = Lazy::new(|| re(r"[ \t]+([,.;:?!])"));
static REPEATED_COMMA: Lazy<Regex> = Lazy::new(|| re(r",(?:\s*,)+"));
static COMMA_BEFORE_END: Lazy<Regex> = Lazy::new(|| re(r",\s*([.?!;:])"));
static MULTI_SPACE: Lazy<Regex> = Lazy::new(|| re(r"[ \t]{2,}"));

/// Applies every Gold Flow rule. `remove_fillers` follows the user's
/// filler-word switch; the other rules always run.
pub fn apply(text: &str, remove_fillers: bool) -> String {
    let protected = ABBREVIATION.replace_all(text, |c: &regex::Captures| {
        c[0].replace('.', &ABBR_DOT.to_string())
    });
    let mut out = spoken_punctuation(&protected);
    out = self_corrections(&out);
    if remove_fillers {
        out = fillers(&out);
    }
    out = numbered_list(&out);
    tidy(&out)
}

fn spoken_punctuation(text: &str) -> String {
    let mut out = text.to_string();
    for (pattern, with) in SPOKEN_ALWAYS.iter() {
        out = pattern.replace_all(&out, with.as_str()).into_owned();
    }
    for (pattern, with) in SPOKEN_AT_END.iter() {
        // Run twice: adjacent matches share the space between them.
        for _ in 0..2 {
            out = pattern.replace_all(&out, with.as_str()).into_owned();
        }
    }
    out
}

/// Index just after the last sentence end in `s` (0 when there is none).
fn last_sentence_start(s: &str) -> usize {
    s.char_indices()
        .filter(|(_, c)| matches!(*c, '.' | '?' | '!' | '\n' | CAP))
        .map(|(i, c)| i + c.len_utf8())
        .next_back()
        .unwrap_or(0)
}

fn is_lead_in(words: &str) -> bool {
    let cleaned: String = words
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect();
    cleaned.split_whitespace().all(|w| {
        matches!(
            w.to_lowercase().as_str(),
            "actually" | "no" | "oh" | "um" | "uh" | "sorry" | "okay" | "ok" | "wait"
        )
    })
}

fn self_corrections(text: &str) -> String {
    let mut out = text.to_string();

    // "scratch that" drops the clause it ends; said on its own after a
    // sentence ("Monday. Actually, scratch that"), it drops that sentence.
    while let Some(found) = SCRATCH_THAT.find(&out) {
        let before = &out[..found.start()];
        let mut cut = last_sentence_start(before);
        if is_lead_in(&before[cut..]) {
            let trimmed = before[..cut].trim_end_matches(['.', '?', '!', '\n', CAP, ' ']);
            cut = last_sentence_start(trimmed);
        }
        let after = out[found.end()..]
            .trim_start_matches([',', ' '])
            .to_string();
        let mut kept = out[..cut].to_string();
        if !kept.is_empty() && !kept.ends_with([' ', '\n']) {
            kept.push(' ');
        }
        kept.push(CAP);
        out = kept + &after;
    }

    // "no wait": the words after it replace the words before it. When the
    // correction starts with a word already said ("call John, no wait, call
    // Mike"), everything from that word goes; otherwise the last word does.
    while let Some(found) = NO_WAIT.find(&out) {
        let before = out[..found.start()].to_string();
        let after = out[found.end()..].to_string();
        let first_after = after
            .split_whitespace()
            .next()
            .map(|w| {
                w.trim_matches(|c: char| !c.is_alphanumeric())
                    .to_lowercase()
            })
            .unwrap_or_default();
        let clause_start = last_sentence_start(&before);
        let clause = &before[clause_start..];
        let restart = if first_after.is_empty() {
            None
        } else {
            clause
                .match_indices(|_: char| true)
                .map(|(i, _)| i)
                .filter(|&i| i == 0 || clause[..i].ends_with(' '))
                .rfind(|&i| {
                    clause[i..]
                        .split_whitespace()
                        .next()
                        .map(|w| {
                            w.trim_matches(|c: char| !c.is_alphanumeric())
                                .to_lowercase()
                        })
                        .as_deref()
                        == Some(first_after.as_str())
                })
        };
        let cut = match restart {
            Some(i) => clause_start + i,
            None => before
                .trim_end()
                .rfind(' ')
                .map(|i| (i + 1).max(clause_start))
                .unwrap_or(clause_start),
        };
        let restarts_sentence = cut == clause_start;
        let mut kept = before[..cut].to_string();
        if restarts_sentence {
            kept.push(CAP);
        }
        out = kept + &after;
    }

    NO_SWAP.replace_all(&out, "$2").into_owned()
}

fn fillers(text: &str) -> String {
    let mut out = YOU_KNOW.replace_all(text, ",").into_owned();
    out = SO_YEAH_END.replace_all(&out, "").into_owned();

    // A capitalized filler that opened a sentence hands its capital on.
    let mut kept = String::with_capacity(out.len());
    let mut resume = 0;
    for filler in FILLER.find_iter(&out) {
        kept.push_str(&out[resume..filler.start()]);
        let word = filler.as_str().trim_start_matches([',', ' ']);
        let opens = kept
            .trim_end()
            .chars()
            .next_back()
            .is_none_or(|c| matches!(c, '.' | '?' | '!' | '\n' | CAP));
        if opens && word.starts_with(char::is_uppercase) {
            kept.push(CAP);
        }
        kept.push(' ');
        resume = filler.end();
    }
    kept.push_str(&out[resume..]);
    kept
}

fn list_number(word: &str) -> Option<u32> {
    match word.to_lowercase().as_str() {
        "one" | "1" => Some(1),
        "two" | "2" => Some(2),
        "three" | "3" => Some(3),
        "four" | "4" => Some(4),
        "five" | "5" => Some(5),
        "six" | "6" => Some(6),
        "seven" | "7" => Some(7),
        "eight" | "8" => Some(8),
        "nine" | "9" => Some(9),
        "ten" | "10" => Some(10),
        _ => None,
    }
}

/// "number one milk number two eggs" becomes a numbered list, but only when
/// the numbers run 1, 2, 3... with at least two items.
fn numbered_list(text: &str) -> String {
    let marks: Vec<_> = LIST_MARK.captures_iter(text).collect();
    if marks.len() < 2 {
        return text.to_string();
    }
    let in_order = marks
        .iter()
        .enumerate()
        .all(|(i, c)| list_number(&c[1]) == Some(i as u32 + 1));
    if !in_order {
        return text.to_string();
    }

    let first = marks[0].get(0).expect("match").start();
    let mut out = text[..first].trim_end().to_string();
    if !out.is_empty() {
        if !out.ends_with([':', '.', '?', '!']) {
            out.push(':');
        }
        out.push('\n');
    }
    for (i, mark) in marks.iter().enumerate() {
        let whole = mark.get(0).expect("match");
        let end = marks
            .get(i + 1)
            .map(|m| m.get(0).expect("match").start())
            .unwrap_or(text.len());
        let item = text[whole.end()..end]
            .trim()
            .trim_end_matches([',', ';'])
            .trim();
        let mut chars = item.chars();
        let item = match chars.next() {
            Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
            None => String::new(),
        };
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&format!("{}. {}", i + 1, item));
    }
    out
}

fn tidy(text: &str) -> String {
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            let mut l = REPEATED_COMMA.replace_all(line, ",").into_owned();
            l = SPACE_BEFORE_MARK.replace_all(&l, "$1").into_owned();
            l = COMMA_BEFORE_END.replace_all(&l, "$1").into_owned();
            l = MULTI_SPACE.replace_all(&l, " ").into_owned();
            l.trim_matches([' ', '\t'])
                .trim_start_matches(',')
                .trim_start()
                .to_string()
        })
        .collect();
    // An abbreviation's dot also ends the sentence: "at 4 p.m." + "." is one dot.
    let joined = lines
        .join("\n")
        .replace(&format!("{ABBR_DOT}."), &ABBR_DOT.to_string())
        .replace(ABBR_DOT, ".");

    // Settle every owed capital, then drop the markers.
    let mut out = String::with_capacity(joined.len());
    let mut owed = false;
    for (i, c) in joined.chars().enumerate() {
        if c == CAP {
            owed = true;
            continue;
        }
        if i == 0 && c.is_lowercase() && joined.len() > 1 {
            // A rule may have removed the sentence's first word.
            owed = true;
        }
        if owed && c.is_alphanumeric() {
            out.extend(c.to_uppercase());
            owed = false;
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::apply;

    fn rules(s: &str) -> String {
        apply(s, true)
    }

    #[test]
    fn spoken_marks_become_symbols() {
        assert_eq!(
            rules("Hello comma how are you question mark"),
            "Hello, how are you?"
        );
        assert_eq!(
            rules("Hello, comma, how are you, question mark."),
            "Hello, how are you?"
        );
        assert_eq!(
            rules("Great exclamation point see you soon"),
            "Great! See you soon"
        );
        assert_eq!(rules("Dear Sam new line thanks"), "Dear Sam\nthanks");
        assert_eq!(
            rules("First part new paragraph second part"),
            "First part\n\nsecond part"
        );
    }

    #[test]
    fn period_only_counts_at_a_sentence_end() {
        assert_eq!(
            rules("The trial period ends today"),
            "The trial period ends today"
        );
        assert_eq!(rules("Send it today period"), "Send it today.");
        assert_eq!(
            rules("Send it today period Thanks"),
            "Send it today. Thanks"
        );
    }

    #[test]
    fn scratch_that_drops_what_it_ends() {
        assert_eq!(
            rules("Send it Monday. Actually, scratch that, send it Tuesday."),
            "Send it Tuesday."
        );
        assert_eq!(
            rules("Hi Dana. The price is ten dollars scratch that the price is twelve dollars."),
            "Hi Dana. The price is twelve dollars."
        );
    }

    #[test]
    fn no_wait_replaces_what_came_before() {
        assert_eq!(rules("Meet at 3, no wait, 4 pm"), "Meet at 4 pm");
        assert_eq!(rules("Call John, no wait, call Mike"), "Call Mike");
        assert_eq!(rules("Friday, no, Monday works"), "Monday works");
    }

    #[test]
    fn fillers_go_and_capitals_stay() {
        assert_eq!(rules("Um, so I think we're good"), "So I think we're good");
        assert_eq!(rules("I uh think we're good"), "I think we're good");
        assert_eq!(
            rules("It's fine, you know, really. So yeah"),
            "It's fine, really."
        );
        assert_eq!(rules("Five mm screws"), "Five mm screws");
    }

    #[test]
    fn fillers_switch_is_respected() {
        assert_eq!(apply("I uh think", false), "I uh think");
    }

    #[test]
    fn numbered_lists() {
        assert_eq!(
            rules("Shopping list number one milk number two eggs number three bread"),
            "Shopping list:\n1. Milk\n2. Eggs\n3. Bread"
        );
        assert_eq!(rules("I am number one"), "I am number one");
        assert_eq!(
            rules("number two and number one"),
            "Number two and number one"
        );
    }

    #[test]
    fn same_input_same_output() {
        let s = "Um, meet at 3, no wait, 4 pm comma okay question mark";
        assert_eq!(rules(s), rules(s));
        assert_eq!(rules(s), "Meet at 4 pm, okay?");
    }

    #[test]
    fn abbreviations_keep_their_dots() {
        // Moran's test sentence as Parakeet wrote it (2026-12-17 recording).
        assert_eq!(
            rules("Meet at three no wait four p.m. comma okay question mark"),
            "Meet at four p.m., okay?"
        );
        assert_eq!(rules("See you at 9 a.m. period"), "See you at 9 a.m.");
        assert_eq!(
            rules("Ship it to the U.S. comma fast"),
            "Ship it to the U.S., fast"
        );
    }

    #[test]
    fn plain_text_is_untouched() {
        let s = "We shipped the update on time, and the team is happy.";
        assert_eq!(rules(s), s);
    }
}
