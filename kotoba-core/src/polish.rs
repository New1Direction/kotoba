//! Offline text polish with Harper (harper-core 2.0, pure Rust).
//!
//! Applied to the final transcript before it is committed:
//! * auto-fixes only lint kinds that repair dictation/ASR mistakes
//!   (a/an, "i", repeated words, their/they're, "could of", comma spacing);
//!   never spelling (would "correct" names), style (Oxford comma) or
//!   rewording lints;
//! * context-aware casing: when dictating into the middle of a sentence,
//!   Moonshine's capitalised first word is lowered unless Harper's
//!   dictionary says it is "I" or a proper noun.
//!
//! Building the curated LintGroup is the expensive part (~260 ms on an M3,
//! seconds on the tablet), so `Polisher` is built once, off the UI thread.

use std::sync::Arc;

use harper_core::linting::{Lint, LintGroup, LintKind, Linter, Suggestion};
use harper_core::spell::{Dictionary, FstDictionary};
use harper_core::OrthFlags;
use harper_core::{Dialect, Document};

const MAX_PASSES: usize = 3;

fn auto_fixable(kind: LintKind) -> bool {
    matches!(
        kind,
        LintKind::Capitalization
            | LintKind::Punctuation
            | LintKind::Repetition
            | LintKind::Grammar
            | LintKind::Agreement
            | LintKind::Typo
            | LintKind::Formatting
            | LintKind::Miscellaneous // e.g. "an test" -> "a test"
            | LintKind::WordChoice // e.g. "could of" -> "could have"
            | LintKind::Eggcorn
            | LintKind::Malapropism
    )
}

pub struct Polisher {
    dict: Arc<FstDictionary>,
    linter: LintGroup,
}

/// One applied change, for logging / UI.
#[derive(Debug, Clone)]
pub struct Fix {
    pub from: String,
    pub to: String,
    pub kind: String,
}

impl Default for Polisher {
    fn default() -> Self {
        Self::new()
    }
}

impl Polisher {
    pub fn new() -> Self {
        let dict = FstDictionary::curated();
        let linter = LintGroup::new_curated(dict.clone(), Dialect::American);
        Self { dict, linter }
    }

    /// Polish `text`. `mid_sentence`: the text before the cursor ends in the
    /// middle of a sentence (so the dictation should not start capitalised).
    pub fn polish(&mut self, text: &str, mid_sentence: bool) -> (String, Vec<Fix>) {
        let mut chars: Vec<char> = text.chars().collect();
        let mut fixes = Vec::new();
        if chars.is_empty() {
            return (String::new(), fixes);
        }
        for _ in 0..MAX_PASSES {
            let doc = Document::new_plain_english_curated_chars(&chars);
            let mut lints: Vec<Lint> = self
                .linter
                .lint(&doc)
                .into_iter()
                .filter(|l| auto_fixable(l.lint_kind) && !l.suggestions.is_empty())
                // a mid-sentence insert must not be re-capitalised
                .filter(|l| !(mid_sentence && l.span.start == 0 && l.lint_kind == LintKind::Capitalization && !is_pronoun_i(&chars, l)))
                .collect();
            if lints.is_empty() {
                break;
            }
            // apply right-to-left so earlier spans stay valid; skip overlaps
            lints.sort_by(|a, b| b.span.start.cmp(&a.span.start).then(a.priority.cmp(&b.priority)));
            let mut applied_any = false;
            let mut floor = usize::MAX; // start of the leftmost applied span
            for l in lints {
                if l.span.end > floor || l.span.end > chars.len() {
                    continue;
                }
                let from: String = chars[l.span.start..l.span.end].iter().collect();
                let to = match &l.suggestions[0] {
                    Suggestion::ReplaceWith(c) => c.iter().collect(),
                    Suggestion::InsertAfter(c) => from.clone() + &c.iter().collect::<String>(),
                    Suggestion::Remove => String::new(),
                };
                l.suggestions[0].apply(l.span, &mut chars);
                fixes.push(Fix { from, to, kind: format!("{:?}", l.lint_kind) });
                floor = l.span.start;
                applied_any = true;
            }
            if !applied_any {
                break;
            }
        }
        if mid_sentence {
            self.lower_first_word(&mut chars);
        }
        (chars.into_iter().collect(), fixes)
    }

    /// Lower the first word unless it is "I…" or a proper noun / unknown word.
    fn lower_first_word(&self, chars: &mut [char]) {
        let end = chars
            .iter()
            .position(|c| !c.is_alphabetic() && *c != '\'')
            .unwrap_or(chars.len());
        if end == 0 || !chars[0].is_uppercase() {
            return;
        }
        let word: String = chars[..end].iter().collect();
        if word == "I" || word.starts_with("I'") {
            return;
        }
        if chars[1..end].iter().any(|c| c.is_uppercase()) {
            return; // acronym / CamelCase
        }
        // lower only if the dictionary spells the word in lowercase
        // ("report") and not as a proper noun / titlecase entry ("Friday")
        let lower = word.to_lowercase();
        let common = self
            .dict
            .get_word_metadata_str(&lower)
            .is_some_and(|m| {
                m.orth_info.contains(OrthFlags::LOWERCASE)
                    && !m.orth_info.contains(OrthFlags::TITLECASE)
                    && !m.is_proper_noun()
            });
        let proper = self
            .dict
            .get_word_metadata_str(&word)
            .is_some_and(|m| m.is_proper_noun() || m.orth_info.contains(OrthFlags::TITLECASE));
        if common && !proper {
            chars[0] = chars[0].to_lowercase().next().unwrap_or(chars[0]);
        }
    }
}

fn is_pronoun_i(chars: &[char], l: &Lint) -> bool {
    let s: String = chars[l.span.start..l.span.end.min(chars.len())].iter().collect();
    s == "i"
}

/// True if the text before the cursor ends mid-sentence.
pub fn ends_mid_sentence(before: &str) -> bool {
    match before.trim_end().chars().last() {
        None => false,
        Some(c) => !matches!(c, '.' | '!' | '?' | '\n' | ':' | ';' | '"' | '\u{201D}'),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p() -> Polisher {
        Polisher::new()
    }

    #[test]
    fn fixes_dictation_mistakes() {
        let mut p = p();
        for (input, want) in [
            ("This is an test.", "This is a test."),
            ("i will be about 10 minutes late to the meeting", "I will be about 10 minutes late to the meeting"),
            ("the the meeting is at noon.", "The meeting is at noon."),
            ("Their going to the store later.", "They're going to the store later."),
            ("I could of done it yesterday.", "I could have done it yesterday."),
        ] {
            let (got, fixes) = p.polish(input, false);
            assert_eq!(got, want, "fixes: {fixes:?}");
        }
    }

    #[test]
    fn leaves_correct_text_and_names_alone() {
        let mut p = p();
        for s in [
            "John Smith works at Anthropic in San Francisco.",
            "Remind me to buy milk, eggs and bread on the way home.", // no Oxford comma
            "What is the weather going to be like tomorrow morning?",
            "Please send the report to the team before Friday.",
            "I will be about 10 minutes late to the meeting.",
            "Open the Notes app and write down this idea before I forget it.",
            "The quick brown fox jumps over the lazy dog.",
            "Best pizza place near me",
        ] {
            let (got, fixes) = p.polish(s, false);
            assert_eq!(got, s, "changed by {fixes:?}");
        }
    }

    #[test]
    fn mid_sentence_casing() {
        let mut p = p();
        assert_eq!(p.polish("The report is late.", true).0, "the report is late.");
        assert_eq!(p.polish("I think so.", true).0, "I think so.");
        assert_eq!(p.polish("Friday works for me.", true).0, "Friday works for me.");
        assert_eq!(p.polish("John said yes.", true).0, "John said yes.");
        assert_eq!(p.polish("NASA called.", true).0, "NASA called.");
        assert_eq!(p.polish("The report is late.", false).0, "The report is late.");
    }

    #[test]
    fn context_detection() {
        assert!(!ends_mid_sentence(""));
        assert!(!ends_mid_sentence("Done. "));
        assert!(ends_mid_sentence("Buy milk and "));
        assert!(!ends_mid_sentence("Really?"));
    }
}
