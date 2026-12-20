//! Personal dictionary: fixes the words the recogniser keeps getting wrong.
//!
//! One entry per line:
//!
//! ```text
//! black well => Blackwell     replacement: whole words, any casing
//! Kotoba                      term: always spelled and cased like this
//! # comment
//! ```
//!
//! * Matching is case-insensitive and on word boundaries, so "art" never
//!   matches inside "start". A possessive still matches ("kotoba's").
//! * A replacement with a capital in it is used as written. An all-lowercase
//!   one is capitalised only where it starts a sentence that was capitalised.
//! * The text is scanned once, left to right, longest entry first. The output
//!   of one entry is never fed to another.
//!
//! No model. A 2,000-entry list costs well under a millisecond per utterance
//! on a desktop CPU.

use std::collections::{HashMap, HashSet};

/// Entries kept from one dictionary text. More are ignored.
pub const MAX_ENTRIES: usize = 2_000;
/// Longer lines are ignored (a pasted paragraph is not an entry).
const MAX_LINE_CHARS: usize = 200;

struct Rule {
    /// lowercase, words separated by one space
    from: Vec<char>,
    to: String,
    /// `to` has a capital: use it as written everywhere
    fixed_case: bool,
}

#[derive(Default)]
struct Table {
    rules: Vec<Rule>,
    /// first char of `from` -> rule indices, longest `from` first
    by_first: HashMap<char, Vec<usize>>,
}

#[derive(Default)]
pub struct Dictionary {
    /// what the user wrote, plus the cased spellings as their own entries
    all: Table,
    /// only "blackwell" -> "Blackwell": safe to run again after Harper
    cased: Table,
    entries: usize,
}

impl Dictionary {
    pub fn parse(text: &str) -> Self {
        // later lines win, so a fix appended to the end takes effect
        let mut user: Vec<(Vec<char>, String)> = Vec::new();
        let mut seen: HashMap<Vec<char>, usize> = HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.chars().count() > MAX_LINE_CHARS {
                continue;
            }
            let (from, to) = match line.split_once("=>") {
                Some((f, t)) => (f, t.trim()),
                None => (line, line),
            };
            let from = normalize(from);
            if from.is_empty() {
                continue;
            }
            let to = to.split_whitespace().collect::<Vec<_>>().join(" ");
            match seen.get(&from) {
                Some(&i) => user[i].1 = to,
                None => {
                    if user.len() == MAX_ENTRIES {
                        continue;
                    }
                    seen.insert(from.clone(), user.len());
                    user.push((from, to));
                }
            }
        }
        let entries = user.len();

        let mut cased: Vec<(Vec<char>, String)> = Vec::new();
        let mut cased_keys: HashSet<Vec<char>> = HashSet::new();
        for (_, to) in &user {
            if has_upper(to) {
                let key = normalize(to);
                if cased_keys.insert(key.clone()) {
                    cased.push((key, to.clone()));
                }
            }
        }
        let mut all = user;
        for (key, to) in &cased {
            if !seen.contains_key(key) {
                all.push((key.clone(), to.clone()));
            }
        }
        Self { all: Table::new(all), cased: Table::new(cased), entries }
    }

    /// Number of entries the user wrote (after de-duplication).
    pub fn len(&self) -> usize {
        self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries == 0
    }

    /// Apply every entry once.
    pub fn apply(&self, text: &str) -> String {
        self.all.replace(text)
    }

    /// Put the dictionary's capitals back ("blackwell" -> "Blackwell").
    /// Idempotent; run after a pass that may have changed casing.
    pub fn recase(&self, text: &str) -> String {
        self.cased.replace(text)
    }
}

impl Table {
    fn new(pairs: Vec<(Vec<char>, String)>) -> Self {
        let rules: Vec<Rule> = pairs
            .into_iter()
            .map(|(from, to)| Rule { from, fixed_case: has_upper(&to), to })
            .collect();
        let mut by_first: HashMap<char, Vec<usize>> = HashMap::new();
        for (i, r) in rules.iter().enumerate() {
            by_first.entry(r.from[0]).or_default().push(i);
        }
        for v in by_first.values_mut() {
            v.sort_by(|a, b| rules[*b].from.len().cmp(&rules[*a].from.len()));
        }
        Self { rules, by_first }
    }

    fn replace(&self, text: &str) -> String {
        if self.rules.is_empty() {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let lower: Vec<char> = chars.iter().map(|c| lower(*c)).collect();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        while i < chars.len() {
            let hit = self.by_first.get(&lower[i]).and_then(|idx| {
                idx.iter().find_map(|&r| {
                    let rule = &self.rules[r];
                    match_at(&lower, i, &rule.from).map(|len| (rule, len))
                })
            });
            match hit {
                Some((rule, len)) => {
                    let lift = !rule.fixed_case
                        && chars[i].is_uppercase()
                        && sentence_start(&chars, i);
                    push_cased(&mut out, &rule.to, lift);
                    i += len;
                }
                None => {
                    out.push(chars[i]);
                    i += 1;
                }
            }
        }
        // an entry with an empty right side deletes: tidy the gap it leaves
        if self.rules.iter().any(|r| r.to.is_empty()) {
            out = tidy_gaps(&out);
        }
        out
    }
}

/// Length of the match of `from` at `lower[i..]`, if it sits on word boundaries.
fn match_at(lower: &[char], i: usize, from: &[char]) -> Option<usize> {
    if from[0].is_alphanumeric() && !left_boundary(lower, i) {
        return None;
    }
    let mut p = i;
    for &f in from {
        if f == ' ' {
            let start = p;
            while p < lower.len() && lower[p] == ' ' {
                p += 1;
            }
            if p == start {
                return None;
            }
        } else {
            if p >= lower.len() || lower[p] != f {
                return None;
            }
            p += 1;
        }
    }
    let last = from[from.len() - 1];
    if last.is_alphanumeric() && !right_boundary(lower, p) {
        return None;
    }
    Some(p - i)
}

fn is_apostrophe(c: char) -> bool {
    c == '\'' || c == '\u{2019}'
}

/// Not in the middle of a word ("art" in "start", "t" in "don't").
fn left_boundary(s: &[char], i: usize) -> bool {
    if i == 0 {
        return true;
    }
    let prev = s[i - 1];
    if prev.is_alphanumeric() {
        return false;
    }
    !(is_apostrophe(prev) && i >= 2 && s[i - 2].is_alphanumeric())
}

/// The word ends here. "don" does not end in "don't"; "kotoba" does in "kotoba's".
fn right_boundary(s: &[char], p: usize) -> bool {
    if p >= s.len() {
        return true;
    }
    if s[p].is_alphanumeric() {
        return false;
    }
    if is_apostrophe(s[p]) && p + 1 < s.len() && s[p + 1].is_alphanumeric() {
        let possessive = s[p + 1] == 's' && (p + 2 >= s.len() || !s[p + 2].is_alphanumeric());
        return possessive;
    }
    true
}

/// True if position `i` is the first word of a sentence.
pub(crate) fn sentence_start(chars: &[char], i: usize) -> bool {
    let mut j = i;
    while j > 0 {
        let c = chars[j - 1];
        if c == '\n' {
            return true;
        }
        if c == ' ' || c == '"' || c == '\u{201C}' || c == '(' {
            j -= 1;
            continue;
        }
        return matches!(c, '.' | '!' | '?');
    }
    true
}

fn push_cased(out: &mut String, to: &str, lift: bool) {
    if !lift {
        out.push_str(to);
        return;
    }
    let mut it = to.chars();
    if let Some(first) = it.next() {
        out.extend(first.to_uppercase());
        out.push_str(it.as_str());
    }
}

/// Collapse the double space (or the space before punctuation) a deletion leaves.
fn tidy_gaps(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let after_space = out.ends_with(' ');
        if c == ' ' && (after_space || out.is_empty() || out.ends_with('\n')) {
            continue;
        }
        if after_space && matches!(c, ',' | '.' | '!' | '?' | ';' | ':') {
            out.pop();
            // "was, you know, fine" -> "was, fine", not "was,, fine"
            if c == ',' && out.ends_with(',') {
                out.push(' ');
                continue;
            }
        }
        out.push(c);
    }
    out.trim_end_matches(' ').to_string()
}

fn has_upper(s: &str) -> bool {
    s.chars().any(|c| c.is_uppercase())
}

/// One char in, one char out, so indices into the text stay aligned.
pub(crate) fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn normalize(s: &str) -> Vec<char> {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .map(lower)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(text: &str) -> Dictionary {
        Dictionary::parse(text)
    }

    #[test]
    fn replacements_and_terms() {
        let dict = d("black well => Blackwell\nKotoba\nrepo dot ing => repo.ing\n# note\n\ngonna => going to");
        assert_eq!(dict.len(), 4);
        for (input, want) in [
            ("Run it on black well tonight.", "Run it on Blackwell tonight."),
            ("Run it on Black Well tonight.", "Run it on Blackwell tonight."),
            ("blackwell is fast", "Blackwell is fast"),
            ("I built kotoba last month.", "I built Kotoba last month."),
            ("KOTOBA's core is Rust.", "Kotoba's core is Rust."),
            ("Post it on repo dot ing.", "Post it on repo.ing."),
            ("Repo dot ing is live.", "Repo.ing is live."),
            ("I am gonna go.", "I am going to go."),
            ("Gonna go now.", "Going to go now."),
            ("He said Gonna.", "He said going to."),
        ] {
            assert_eq!(dict.apply(input), want, "input {input:?}");
        }
    }

    #[test]
    fn whole_words_only() {
        let dict = d("art => Art\ndon => Don\nt => T");
        for s in ["Let's start the cart.", "I don't know.", "It isn't smart."] {
            assert_eq!(dict.apply(s), s);
        }
        assert_eq!(dict.apply("art is long"), "Art is long");
        assert_eq!(dict.apply("ask don."), "ask Don.");
    }

    #[test]
    fn longest_entry_wins_and_no_chaining() {
        let dict = d("new york => NYC\nnew york city => New York City\na => b\nb => c");
        assert_eq!(dict.apply("I love new york city."), "I love New York City.");
        assert_eq!(dict.apply("I love new york."), "I love NYC.");
        assert_eq!(dict.apply("a b"), "b c");
    }

    #[test]
    fn later_line_overrides_and_limits_hold() {
        let dict = d("teh => the\nteh => The Thing");
        assert_eq!(dict.len(), 1);
        assert_eq!(dict.apply("teh"), "The Thing");

        let many: String = (0..MAX_ENTRIES + 50).map(|i| format!("w{i} => x{i}\n")).collect();
        assert_eq!(d(&many).len(), MAX_ENTRIES);

        let long = format!("{} => x", "a".repeat(MAX_LINE_CHARS + 1));
        assert!(d(&long).is_empty());
        assert!(d("=> nothing\n   \n#x").is_empty());
    }

    #[test]
    fn empty_right_side_deletes() {
        let dict = d("you know =>\nlike =>");
        assert_eq!(dict.apply("It was, you know, fine."), "It was, fine.");
        assert_eq!(dict.apply("It is like really good"), "It is really good");
    }

    #[test]
    fn recase_is_idempotent_and_only_touches_cased_entries() {
        let dict = d("black well => Blackwell\niPhone\ngonna => going to");
        assert_eq!(dict.recase("IPhone and blackwell"), "iPhone and Blackwell");
        assert_eq!(dict.recase("iPhone and Blackwell"), "iPhone and Blackwell");
        // not a casing entry: left alone by recase
        assert_eq!(dict.recase("black well, gonna, Going to"), "black well, gonna, Going to");
    }

    #[test]
    fn symbols_and_unicode() {
        let dict = d("c plus plus => C++\ncafe => café\n.net => .NET");
        assert_eq!(dict.apply("I write c plus plus."), "I write C++.");
        assert_eq!(dict.apply("Meet at the cafe"), "Meet at the café");
        assert_eq!(dict.apply("It runs on .net now"), "It runs on .NET now");
        assert_eq!(d("").apply("unchanged ünïcödé"), "unchanged ünïcödé");
    }
}
