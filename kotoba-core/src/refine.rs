//! The text pass between the recogniser and the text field.
//!
//! Rules only, no second model: this has to run on a 2 GB tablet in a few
//! milliseconds. In order:
//!
//! 1. Fillers: "Um, I think so." becomes "I think so."
//! 2. Dictionary: "black well" becomes "Blackwell" (see `dict`).
//! 3. "scratch that" drops the sentence before it. With no sentence before
//!    it, it asks the host to remove the previous dictation.
//! 4. Harper polish: grammar and casing (see `polish`).
//! 5. Field mode: no final period in search boxes and chat apps.
//! 6. Line breaks, bullets and explicit punctuation.
//!
//! Spoken commands only fire where they cannot be ordinary speech: as a
//! clause of their own ("…done. New line. Next…") or as the last words of the
//! utterance. "Start a new line of products" and "scratch that itch" stay text.

use crate::dict::{lower, Dictionary};
use crate::polish::{ends_mid_sentence, Polisher};

/// Run Harper (when it is built).
pub const FLAG_POLISH: u32 = 1;
/// "scratch that".
pub const FLAG_COMMANDS: u32 = 1 << 1;
/// Drop "um" / "uh".
pub const FLAG_FILLERS: u32 = 1 << 2;
/// "new line" / "new paragraph". Leave off for single-line fields.
pub const FLAG_NEWLINES: u32 = 1 << 3;
/// Explicit "insert comma" etc. and (with NEWLINES) "new bullet".
pub const FLAG_FORMAT: u32 = 1 << 4;
/// The mode sits in bits 8..16 of the flags word.
pub const MODE_SHIFT: u32 = 8;
pub const MODE_MINIMAL: u32 = 0;
pub const MODE_SEARCH: u32 = 1;
pub const MODE_CASUAL: u32 = 2;

/// How the text should fit the field it goes into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Leave the text as dictated.
    #[default]
    Minimal,
    /// Search box, address bar: no final period.
    Search,
    /// Chat apps: no final period.
    Casual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Options {
    pub polish: bool,
    pub commands: bool,
    pub newlines: bool,
    pub format: bool,
    pub fillers: bool,
    pub mode: Mode,
}

impl Options {
    /// Unknown bits and unknown modes are ignored, so an older library keeps
    /// working with a newer host.
    pub fn from_flags(flags: u32) -> Self {
        Self {
            polish: flags & FLAG_POLISH != 0,
            commands: flags & FLAG_COMMANDS != 0,
            format: flags & FLAG_FORMAT != 0,
            newlines: flags & FLAG_NEWLINES != 0,
            fillers: flags & FLAG_FILLERS != 0,
            mode: match (flags >> MODE_SHIFT) & 0xff {
                MODE_SEARCH => Mode::Search,
                MODE_CASUAL => Mode::Casual,
                _ => Mode::Minimal,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Refined {
    /// Text to type. May be empty. May start or end with '\n'.
    pub text: String,
    /// The user said "scratch that" with nothing before it in this
    /// utterance: remove the previous dictation, then type `text`.
    pub undo_previous: bool,
}

/// `before_cursor` is the text already in the field. `polisher` is None
/// while Harper is still being built (the text then skips step 4).
pub fn refine(
    raw: &str,
    before_cursor: &str,
    opts: &Options,
    dict: &Dictionary,
    polisher: Option<&mut Polisher>,
) -> Refined {
    let mut text = crate::clean(raw);
    if opts.fillers {
        text = strip_fillers(&text);
    }
    text = dict.apply(&text);
    let mut undo_previous = false;
    if opts.commands {
        (text, undo_previous) = scratch(&text);
    }
    if let (true, Some(p)) = (opts.polish, polisher) {
        if !text.is_empty() {
            text = p.polish(&text, ends_mid_sentence(before_cursor)).0;
            // Harper may re-capitalise a sentence start: "iPhone" -> "IPhone"
            text = dict.recase(&text);
        }
    }
    if opts.mode != Mode::Minimal {
        text = drop_final_period(&text);
    }
    // Do this last so an explicit period survives chat mode.
    if opts.commands && (opts.newlines || opts.format) {
        text = format_commands(&text, opts, before_cursor);
    }
    Refined { text: text.trim_matches(' ').to_string(), undo_previous }
}

// ---- fillers ----------------------------------------------------------------

const FILLERS: &[&str] = &["um", "umm", "uh", "uhh", "uhm", "erm"];

/// Part of a word for boundary checks: "uh-huh" and "um's" are not fillers.
fn wordish(c: char) -> bool {
    c.is_alphanumeric() || c == '\'' || c == '\u{2019}' || c == '-'
}

fn is_terminal(c: char) -> bool {
    matches!(c, '.' | '!' | '?')
}

fn is_clause_punct(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | ',' | ';' | ':')
}

/// The output so far ends a sentence (or is empty).
fn at_sentence_start(out: &[char]) -> bool {
    match out.iter().rev().find(|c| **c != ' ') {
        None => true,
        Some(c) => is_terminal(*c) || *c == '\n',
    }
}

fn push_char(out: &mut Vec<char>, c: char, capitalise: &mut bool) {
    if *capitalise && c.is_alphabetic() {
        out.extend(c.to_uppercase());
        *capitalise = false;
    } else {
        if *capitalise && c.is_numeric() {
            *capitalise = false;
        }
        out.push(c);
    }
}

fn strip_fillers(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut out: Vec<char> = Vec::with_capacity(n);
    let mut capitalise = false;
    let mut i = 0;
    while i < n {
        let word_start = chars[i].is_alphabetic() && (i == 0 || !wordish(chars[i - 1]));
        if word_start {
            let mut e = i;
            while e < n && chars[e].is_alphabetic() {
                e += 1;
            }
            let word: String = chars[i..e].iter().map(|c| lower(*c)).collect();
            let ends_word = e == n || !wordish(chars[e]);
            if ends_word && FILLERS.contains(&word.as_str()) && !starts_interjection(&chars, e) {
                // what follows the filler: ", " or "... " or just spaces
                let mut j = e;
                if j < n && (chars[j] == ',' || chars[j] == '\u{2026}') {
                    j += 1;
                } else if j + 1 < n && chars[j] == '.' && chars[j + 1] == '.' {
                    while j < n && chars[j] == '.' {
                        j += 1;
                    }
                }
                while j < n && chars[j] == ' ' {
                    j += 1;
                }
                let starts_sentence = at_sentence_start(&out);
                if j >= n || is_terminal(chars[j]) {
                    if starts_sentence {
                        // the filler was the whole sentence: drop its period too
                        while j < n && is_terminal(chars[j]) {
                            j += 1;
                        }
                        while j < n && chars[j] == ' ' {
                            j += 1;
                        }
                    } else {
                        // "It was, uh." -> "It was."
                        while out.last() == Some(&' ') {
                            out.pop();
                        }
                        if out.last() == Some(&',') {
                            out.pop();
                        }
                    }
                } else if starts_sentence {
                    capitalise = true;
                }
                i = j;
                continue;
            }
        }
        push_char(&mut out, chars[i], &mut capitalise);
        i += 1;
    }
    let s: String = out.into_iter().collect();
    s.trim_matches(' ').to_string()
}

/// "uh oh" and "uh huh" are words, not hesitation.
fn starts_interjection(chars: &[char], e: usize) -> bool {
    let rest: String = chars[e..]
        .iter()
        .skip_while(|c| **c == ' ' || **c == '-')
        .take_while(|c| c.is_alphabetic())
        .map(|c| lower(*c))
        .collect();
    rest == "oh" || rest == "huh"
}

// ---- spoken commands --------------------------------------------------------

/// End index of `phrase` (lowercase, single spaces) at `low[i..]`, on word boundaries.
fn phrase_at(low: &[char], i: usize, phrase: &str) -> Option<usize> {
    if i > 0 && wordish(low[i - 1]) {
        return None;
    }
    let mut p = i;
    for f in phrase.chars() {
        if f == ' ' {
            let start = p;
            while p < low.len() && low[p] == ' ' {
                p += 1;
            }
            if p == start {
                return None;
            }
        } else {
            if p >= low.len() || low[p] != f {
                return None;
            }
            p += 1;
        }
    }
    (p >= low.len() || !wordish(low[p])).then_some(p)
}

/// If the phrase ending at `end` closes its clause (end of text, or
/// punctuation), the index where the following text starts.
fn clause_end(chars: &[char], end: usize) -> Option<usize> {
    let n = chars.len();
    let mut j = end;
    while j < n && chars[j] == ' ' {
        j += 1;
    }
    if j >= n {
        return Some(n);
    }
    if !is_clause_punct(chars[j]) {
        return None;
    }
    while j < n && is_clause_punct(chars[j]) {
        j += 1;
    }
    while j < n && chars[j] == ' ' {
        j += 1;
    }
    Some(j)
}

/// The output so far ends a clause (or is empty).
fn clause_start(out: &[char]) -> bool {
    match out.iter().rev().find(|c| **c != ' ') {
        None => true,
        Some(c) => is_clause_punct(*c) || *c == '\n',
    }
}

/// Remove the sentence at the end of `out`. False if there was nothing to remove.
fn drop_last_sentence(out: &mut Vec<char>) -> bool {
    while matches!(out.last(), Some(' ' | ',' | ';' | ':')) {
        out.pop();
    }
    if out.is_empty() || out.last() == Some(&'\n') {
        return false;
    }
    // "Send it to John. Scratch that." -> the finished sentence goes
    while out.last().is_some_and(|c| is_terminal(*c)) {
        out.pop();
    }
    // back to the end of the sentence before it ("3.5" is not an end)
    let cut = (0..out.len()).rev().find(|&k| {
        out[k] == '\n' || (is_terminal(out[k]) && (k + 1 == out.len() || out[k + 1] == ' '))
    });
    match cut {
        Some(k) => {
            out.truncate(k + 1);
            if out[k] != '\n' {
                out.push(' ');
            }
        }
        None => out.clear(),
    }
    true
}

/// "scratch that": returns the text and whether the previous dictation
/// should be removed.
fn scratch(text: &str) -> (String, bool) {
    let chars: Vec<char> = text.chars().collect();
    let low: Vec<char> = chars.iter().map(|c| lower(*c)).collect();
    let n = chars.len();
    let mut out: Vec<char> = Vec::with_capacity(n);
    let mut undo = false;
    let mut capitalise = false;
    let mut i = 0;
    while i < n {
        if let Some(next) = phrase_at(&low, i, "scratch that").and_then(|e| clause_end(&chars, e)) {
            if next >= n || clause_start(&out) {
                if !drop_last_sentence(&mut out) {
                    undo = true;
                }
                capitalise = true;
                i = next;
                continue;
            }
        }
        push_char(&mut out, chars[i], &mut capitalise);
        i += 1;
    }
    let s: String = out.into_iter().collect();
    (s.trim_matches(' ').to_string(), undo)
}

const BREAKS: &[(&str, &str)] = &[("new paragraph", "\n\n"), ("new line", "\n"), ("newline", "\n")];

/// Words that make "new line" a noun phrase: "start a new line".
const DETERMINERS: &[&str] = &[
    "a", "an", "the", "this", "that", "another", "each", "every", "one", "our", "your", "my", "his",
    "her", "their", "its", "brand", "whole", "entire", "same", "first", "second",
];

fn after_determiner(out: &[char]) -> bool {
    let end = out.iter().rposition(|c| *c != ' ').map_or(0, |k| k + 1);
    let start = out[..end].iter().rposition(|c| !c.is_alphabetic()).map_or(0, |k| k + 1);
    let word: String = out[start..end].iter().map(|c| lower(*c)).collect();
    DETERMINERS.contains(&word.as_str())
}

const MARKS: &[(&str, char)] = &[
    ("insert comma", ','),
    ("insert period", '.'),
    ("insert question mark", '?'),
    ("insert exclamation mark", '!'),
    ("insert colon", ':'),
    ("insert semicolon", ';'),
];

fn format_commands(text: &str, opts: &Options, before: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let low: Vec<char> = chars.iter().map(|c| lower(*c)).collect();
    let n = chars.len();
    let mut out: Vec<char> = Vec::with_capacity(n);
    let mut capitalise = false;
    let mut i = 0;
    'scan: while i < n {
        if opts.format && clause_start(&out) {
            // Require a complete command clause. Ordinary words like "period"
            // or "insert comma after the name" stay literal.
            for &(phrase, mark) in MARKS {
                if let Some(next) = phrase_at(&low, i, phrase).and_then(|e| clause_end(&chars, e)) {
                    while matches!(out.last(), Some(' ' | ',' | ';' | ':')) {
                        out.pop();
                    }
                    // Replace the recogniser's automatic punctuation, never
                    // edit previously committed text or an ellipsis.
                    if out.last().is_some_and(|c| is_terminal(*c))
                        && !out.ends_with(&['.', '.'])
                    {
                        out.pop();
                    }
                    out.push(mark);
                    if next < n {
                        out.push(' ');
                    }
                    capitalise = is_terminal(mark);
                    i = next;
                    continue 'scan;
                }
            }
            if opts.newlines {
                if let Some(next) = phrase_at(&low, i, "new bullet").and_then(|e| clause_end(&chars, e)) {
                    while matches!(out.last(), Some(' ' | ',' | ';' | ':')) {
                        out.pop();
                    }
                    if out.last().copied().or_else(|| before.chars().last()).is_some_and(|c| c != '\n') {
                        out.push('\n');
                    }
                    out.push('•');
                    if next < n {
                        out.push(' ');
                    }
                    capitalise = true;
                    i = next;
                    continue 'scan;
                }
            }
        }
        for (phrase, br) in if opts.newlines { BREAKS } else { &[] } {
            let Some(next) = phrase_at(&low, i, phrase).and_then(|e| clause_end(&chars, e)) else {
                continue;
            };
            let last_words = next >= n && !out.is_empty() && !after_determiner(&out);
            if clause_start(&out) || last_words {
                while matches!(out.last(), Some(' ' | ',' | ';' | ':')) {
                    out.pop();
                }
                out.extend(br.chars());
                capitalise = true;
                i = next;
                continue 'scan;
            }
        }
        push_char(&mut out, chars[i], &mut capitalise);
        i += 1;
    }
    out.into_iter().collect()
}

// ---- field mode -------------------------------------------------------------

/// "Best pizza near me." -> "Best pizza near me". Keeps "...", "?", "!" and
/// abbreviations ("U.S.", "e.g.").
fn drop_final_period(text: &str) -> String {
    let t = text.trim_end_matches(' ');
    let Some(body) = t.strip_suffix('.') else {
        return t.to_string();
    };
    if body.ends_with('.') || body.is_empty() || body.ends_with('\n') {
        return t.to_string();
    }
    let last_word = body.rsplit(|c: char| c.is_whitespace()).next().unwrap_or("");
    if last_word.contains('.') {
        return t.to_string();
    }
    body.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: u32 = FLAG_POLISH | FLAG_COMMANDS | FLAG_FILLERS | FLAG_NEWLINES;

    fn run(raw: &str, flags: u32) -> Refined {
        refine(raw, "", &Options::from_flags(flags), &Dictionary::default(), None)
    }

    fn text(raw: &str, flags: u32) -> String {
        let r = run(raw, flags);
        assert!(!r.undo_previous, "unexpected undo for {raw:?}");
        r.text
    }

    #[test]
    fn explicit_formatting_and_literal_speech() {
        let fmt = FLAG_COMMANDS | FLAG_FORMAT;
        assert_eq!(text("Wait. Insert comma. please.", fmt), "Wait, please.");
        assert_eq!(text("Ready. Insert question mark. go.", fmt), "Ready? Go.");
        assert_eq!(text("INSERT EXCLAMATION MARK!", fmt), "!");
        assert_eq!(text("Insert semicolon", fmt), ";");
        assert_eq!(text("Hello, insert colon.", fmt), "Hello:");
        assert_eq!(text("Done. Insert period.", fmt | (MODE_CASUAL << MODE_SHIFT)), "Done.");
        for raw in ["What is a period?", "Please insert comma after the first word.",
                    "Insert comma after the first word.", "A new bullet.", "New bullet. Milk."] {
            assert_eq!(text(raw, fmt), raw);
        }
        assert_eq!(text("Insert comma.", FLAG_COMMANDS), "Insert comma.");
        assert_eq!(text("Insert comma.", FLAG_FORMAT), "Insert comma.");
    }

    #[test]
    fn bullet_list_respects_the_editor() {
        let flags = FLAG_COMMANDS | FLAG_FORMAT | FLAG_NEWLINES;
        assert_eq!(text("New bullet. milk. New bullet. eggs.", flags), "• Milk.\n• Eggs.");
        assert_eq!(text("Try a new bullet.", flags), "Try a new bullet.");
        assert_eq!(text("New bullet point.", flags), "New bullet point.");
        for (before, want) in [("Things", "\n• One"), ("Things\n", "• One"), ("", "• One")] {
            let out = refine("New bullet. one", before, &Options::from_flags(flags),
                             &Dictionary::default(), None);
            assert_eq!(out.text, want);
            assert!(!out.undo_previous);
        }
    }

    #[test]
    fn flags_round_trip() {
        let o = Options::from_flags(FLAG_POLISH | FLAG_NEWLINES | (MODE_CASUAL << MODE_SHIFT));
        assert!(o.polish && o.newlines && !o.commands && !o.fillers);
        assert_eq!(o.mode, Mode::Casual);
        assert_eq!(Options::from_flags(MODE_SEARCH << MODE_SHIFT).mode, Mode::Search);
        // a mode from a newer host falls back to minimal
        assert_eq!(Options::from_flags(77 << MODE_SHIFT).mode, Mode::Minimal);
        assert_eq!(Options::from_flags(0), Options::default());
    }

    #[test]
    fn nothing_enabled_changes_nothing() {
        for s in [
            "Um, scratch that. New line.",
            "Best pizza place near me.",
            "The quick brown fox jumps over the lazy dog.",
        ] {
            assert_eq!(text(s, 0), s);
        }
        assert_eq!(text("  two   spaces ", 0), "two spaces");
        assert_eq!(text("", ALL), "");
    }

    #[test]
    fn fillers() {
        for (input, want) in [
            ("Um, I think so.", "I think so."),
            ("um so yeah", "So yeah"),
            ("I think, um, that it works.", "I think, that it works."),
            ("It was, uh.", "It was."),
            ("Send the, uh, report to the team.", "Send the, report to the team."),
            ("Hello. Um. Goodbye.", "Hello. Goodbye."),
            ("Uh... what was I saying?", "What was I saying?"),
            ("Um.", ""),
            ("uh", ""),
            // not fillers
            ("Uh oh, that broke.", "Uh oh, that broke."),
            ("He said uh-huh.", "He said uh-huh."),
            ("The umbrella is by the drum.", "The umbrella is by the drum."),
            ("Uhura and Erma called.", "Uhura and Erma called."),
        ] {
            assert_eq!(text(input, FLAG_FILLERS), want, "input {input:?}");
        }
    }

    #[test]
    fn scratch_that_inside_one_utterance() {
        for (input, want) in [
            ("Send it to John. Scratch that. Send it to Mary.", "Send it to Mary."),
            ("Send it to John, scratch that, send it to Mary.", "Send it to Mary."),
            ("First point. Second point. Scratch that.", "First point."),
            ("Call me at five scratch that", ""),
            ("It costs 3.5 dollars. Scratch that. It is free.", "It is free."),
            ("One. Two. Scratch that. Scratch that.", ""),
            // ordinary speech
            ("I need to scratch that itch.", "I need to scratch that itch."),
            ("Then scratch that, and move on.", "Then scratch that, and move on."),
        ] {
            assert_eq!(text(input, FLAG_COMMANDS), want, "input {input:?}");
        }
    }

    #[test]
    fn scratch_that_alone_asks_for_undo() {
        for s in ["Scratch that.", "scratch that", "Scratch that!"] {
            assert_eq!(run(s, FLAG_COMMANDS), Refined { text: String::new(), undo_previous: true });
        }
        assert_eq!(
            run("Scratch that. Send it to Mary.", FLAG_COMMANDS),
            Refined { text: "Send it to Mary.".into(), undo_previous: true }
        );
        // one sentence to drop, then one more "scratch that" with nothing left
        assert!(run("Oops. Scratch that. Scratch that.", FLAG_COMMANDS).undo_previous);
        // off: plain text
        assert_eq!(text("Scratch that.", FLAG_FILLERS), "Scratch that.");
    }

    #[test]
    fn line_breaks() {
        let f = FLAG_COMMANDS | FLAG_NEWLINES;
        for (input, want) in [
            ("Hi John. New line. How are you?", "Hi John.\nHow are you?"),
            ("Hi John, new line, how are you?", "Hi John\nHow are you?"),
            ("Hi John. New paragraph. See you soon.", "Hi John.\n\nSee you soon."),
            ("Milk eggs bread new line", "Milk eggs bread\n"),
            ("New line.", "\n"),
            ("Newline. Next item.", "\nNext item."),
            ("One. New line. New line. Two.", "One.\n\nTwo."),
            // ordinary speech
            ("We should start a new line.", "We should start a new line."),
            ("New line of products launches Friday.", "New line of products launches Friday."),
            ("Add a new paragraph", "Add a new paragraph"),
            ("That is their new line", "That is their new line"),
        ] {
            assert_eq!(text(input, f), want, "input {input:?}");
        }
        // single-line field: the host leaves FLAG_NEWLINES off
        assert_eq!(text("Hi John. New line.", FLAG_COMMANDS), "Hi John. New line.");
        assert_eq!(text("Hi John. New line.", FLAG_NEWLINES), "Hi John. New line.");
    }

    #[test]
    fn field_modes() {
        let search = MODE_SEARCH << MODE_SHIFT;
        let casual = MODE_CASUAL << MODE_SHIFT;
        for (input, want) in [
            ("Best pizza place near me.", "Best pizza place near me"),
            ("Is it open today?", "Is it open today?"),
            ("Sounds good. See you at five.", "Sounds good. See you at five"),
            ("Wait...", "Wait..."),
            ("Made in the U.S.", "Made in the U.S."),
            ("No way!", "No way!"),
            (".", "."),
        ] {
            assert_eq!(text(input, search), want, "input {input:?}");
            assert_eq!(text(input, casual), want, "input {input:?}");
        }
        assert_eq!(text("Best pizza place near me.", 0), "Best pizza place near me.");
    }

    #[test]
    fn dictionary_runs_before_commands_and_modes() {
        let dict = Dictionary::parse("black well => Blackwell\nnext line => new line");
        let opts = Options::from_flags(ALL | (MODE_CASUAL << MODE_SHIFT));
        let r = refine("Um, run it on black well. Next line. Then ship it.", "", &opts, &dict, None);
        assert_eq!(r.text, "Run it on Blackwell.\nThen ship it");
    }

    /// Random mixes of trigger phrases, punctuation and odd characters, with
    /// every flag combination: the pass must never panic (it indexes chars)
    /// and must never grow the text beyond what the dictionary adds.
    #[test]
    fn odd_input_never_panics() {
        const PIECES: &[&str] = &[
            "scratch that", "Scratch that.", "new line", "New paragraph", "newline", "um", "Uh,",
            "uh-huh", "a", "the", "I", "black well", "kotoba's", ".", ",", "?", "!", ":", ";", "...",
            "\u{2026}", " ", "  ", "'", "\u{2019}s", "-", "3.5", "U.S.", "é", "日本語", "İ", "ß", "🙂",
            "word", "Word.", "\n", "\t",
        ];
        let dict = Dictionary::parse("black well => Blackwell\nkotoba\nthe =>\nİ => i\nword => two words");
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for case in 0..4_000 {
            let n = next() % 12;
            let mut raw = String::new();
            for _ in 0..n {
                raw.push_str(PIECES[(next() % PIECES.len() as u64) as usize]);
                if next() % 3 != 0 {
                    raw.push(' ');
                }
            }
            let flags = (case as u32 % 16) | ((case as u32 / 16 % 3) << MODE_SHIFT);
            let before = if case % 2 == 0 { "" } else { "and then " };
            let r = refine(&raw, before, &Options::from_flags(flags), &dict, None);
            assert!(r.text.len() <= raw.len() * 2 + 8, "{raw:?} -> {:?}", r.text);
            assert!(!r.text.starts_with(' ') && !r.text.ends_with(' '), "{raw:?} -> {:?}", r.text);
        }
    }

    #[test]
    fn full_pass_with_harper() {
        let mut p = Polisher::new();
        let dict = Dictionary::parse("iPhone\nkotoba => Kotoba");
        let opts = Options::from_flags(ALL);
        let mut go = |raw: &str, before: &str| refine(raw, before, &opts, &dict, Some(&mut p));

        assert_eq!(go("um i think this is an good idea.", "").text, "I think this is a good idea.");
        // mid-sentence: lowered, but "I", names and dictionary terms keep their capitals
        assert_eq!(go("The report is late.", "Also, ").text, "the report is late.");
        assert_eq!(go("Kotoba works offline.", "I heard that ").text, "Kotoba works offline.");
        assert_eq!(go("iphone sales are up.", "").text, "iPhone sales are up.");
        assert_eq!(
            go("Send it to John. Scratch that. send it to Mary. New line. Thanks.", "").text,
            "Send it to Mary.\nThanks."
        );
        // correct text and names survive every step
        for s in [
            "John Smith works at Anthropic in San Francisco.",
            "Remind me to buy milk, eggs and bread on the way home.",
            "Please send the report to the team before Friday.",
            "What is the weather going to be like tomorrow morning?",
        ] {
            assert_eq!(go(s, "").text, s);
        }
        // polish requested but Harper still loading: the other steps still run
        let r = refine("um, black well", "", &opts, &Dictionary::parse("black well => Blackwell"), None);
        assert_eq!(r.text, "Blackwell");
    }
}
