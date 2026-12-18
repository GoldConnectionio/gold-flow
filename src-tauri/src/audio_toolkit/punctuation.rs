//! Gold Flow: closes an English dictation with "." or "?" by fixed rules.
//!
//! Some speech models (e.g. Parakeet Unified English) punctuate inside a
//! sentence but drop the mark at the very end of a clip, so "how are you
//! today" lands without its "?". This runs offline, with no AI, so the same
//! words always come out the same way.

/// Words that open a question by themselves.
const WH_WORDS: &[&str] = &[
    "what", "why", "how", "when", "where", "who", "whom", "whose", "which",
];

/// Helper verbs that open a question when a subject follows them
/// ("can we", "do you", "is it"). "do it now" stays a command.
const AUX_WORDS: &[&str] = &[
    "is",
    "are",
    "am",
    "was",
    "were",
    "do",
    "does",
    "did",
    "can",
    "could",
    "would",
    "should",
    "will",
    "shall",
    "may",
    "might",
    "have",
    "has",
    "had",
    "isn't",
    "aren't",
    "wasn't",
    "weren't",
    "don't",
    "doesn't",
    "didn't",
    "can't",
    "couldn't",
    "won't",
    "wouldn't",
    "shouldn't",
    "haven't",
    "hasn't",
];

const SUBJECTS: &[&str] = &[
    "you", "i", "we", "they", "he", "she", "there", "your", "my", "our", "their", "his", "her",
    "anyone", "someone", "everyone", "this", "that", "these", "those",
];

/// "..., right" and similar tags turn a statement into a question.
const TAG_WORDS: &[&str] = &["right", "correct", "okay", "ok", "yeah", "agreed"];

fn words(s: &str) -> Vec<String> {
    s.split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

fn opens_question(clause: &str) -> bool {
    let w = words(clause);
    let Some(first) = w.first() else {
        return false;
    };
    if WH_WORDS.contains(&first.as_str()) {
        return true;
    }
    if AUX_WORDS.contains(&first.as_str()) {
        if let Some(next) = w.get(1) {
            let next = next.as_str();
            // "do it now" is a command; "does it work" is a question.
            if next == "it" {
                return first != "do";
            }
            return SUBJECTS.contains(&next);
        }
    }
    false
}

/// True when the end of `text` reads as a question.
pub fn reads_as_question(text: &str) -> bool {
    // Only the last sentence matters.
    let last_sentence = text
        .rsplit(['.', '!', '?'])
        .find(|s| !s.trim().is_empty())
        .unwrap_or(text);
    let clauses: Vec<&str> = last_sentence
        .split([',', ';', ':'])
        .filter(|c| !c.trim().is_empty())
        .collect();
    let Some(last_clause) = clauses.last() else {
        return false;
    };
    let last_words = words(last_clause);
    if clauses.len() > 1 && last_words.len() == 1 && TAG_WORDS.contains(&last_words[0].as_str()) {
        return true;
    }
    // With a comma, the last clause decides ("When I'm home, call me" is a
    // command; "Hello, how are you" is a question).
    if clauses.len() > 1 {
        return opens_question(last_clause);
    }
    opens_question(last_sentence)
}

/// Adds "?" or "." when the dictation ends without closing punctuation.
/// Text that already ends in punctuation, a quote, a bracket or an emoji is
/// left exactly as it is.
pub fn finish_sentence(text: &str) -> String {
    let trimmed = text.trim_end();
    let Some(last) = trimmed.chars().last() else {
        return text.to_string();
    };
    if !last.is_alphanumeric() {
        return trimmed.to_string();
    }
    let mark = if reads_as_question(trimmed) { '?' } else { '.' };
    format!("{trimmed}{mark}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_get_a_question_mark() {
        assert_eq!(
            finish_sentence("Hello, how are you today"),
            "Hello, how are you today?"
        );
        assert_eq!(
            finish_sentence("What do you think we should do next"),
            "What do you think we should do next?"
        );
        assert_eq!(
            finish_sentence("Can we meet on Friday"),
            "Can we meet on Friday?"
        );
        assert_eq!(finish_sentence("Does it work"), "Does it work?");
        assert_eq!(
            finish_sentence("We ship Friday, right"),
            "We ship Friday, right?"
        );
        assert_eq!(
            finish_sentence("Thanks. Is that okay"),
            "Thanks. Is that okay?"
        );
    }

    #[test]
    fn statements_get_a_period() {
        assert_eq!(
            finish_sentence("Send the proposal Friday"),
            "Send the proposal Friday."
        );
        assert_eq!(finish_sentence("Do it now"), "Do it now.");
        assert_eq!(
            finish_sentence("When I get home, call me"),
            "When I get home, call me."
        );
        assert_eq!(finish_sentence("I think so"), "I think so.");
        assert_eq!(
            finish_sentence("Is that okay? Great, see you then"),
            "Is that okay? Great, see you then."
        );
    }

    #[test]
    fn existing_punctuation_is_kept() {
        assert_eq!(finish_sentence("Done!"), "Done!");
        assert_eq!(finish_sentence("Really?"), "Really?");
        assert_eq!(finish_sentence("He said \"yes\""), "He said \"yes\"");
        assert_eq!(finish_sentence("see (attached)"), "see (attached)");
        assert_eq!(finish_sentence("trailing space. "), "trailing space.");
        assert_eq!(finish_sentence(""), "");
    }
}
