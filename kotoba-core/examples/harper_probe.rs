// What does Harper flag in typical dictation output? (dev tool)
use harper_core::linting::{LintGroup, Linter};
use harper_core::spell::FstDictionary;
use harper_core::{Dialect, Document};
fn main() {
    let t = std::time::Instant::now();
    let mut linter = LintGroup::new_curated(FstDictionary::curated(), Dialect::American);
    println!("linter build: {} ms", t.elapsed().as_millis());
    for s in [
        "This is an test.",
        "i will be about 10 minutes late to the meeting",
        "the the meeting is at noon.",
        "Its going to rain today.",
        "Their going to the store later.",
        "I could of done it yesterday.",
        "please send the report ,to the team",
        "John Smith works at Anthropic in San Francisco.",
        "Remind me to buy milk, eggs and bread on the way home.",
        "Best pizza place is near me",
        "What is the weather going to be like tomorrow morning?",
        "Call mom tomorrow at noon",
    ] {
        let t = std::time::Instant::now();
        let doc = Document::new_plain_english_curated(s);
        let lints = linter.lint(&doc);
        println!("\n{s:?}  ({} us)", t.elapsed().as_micros());
        for l in lints {
            let sug: Vec<String> = l.suggestions.iter().map(|x| format!("{x:?}")).collect();
            let span: String = s.chars().skip(l.span.start).take(l.span.len()).collect();
            println!("  {:?} [{span}] {} -> {}", l.lint_kind, l.message.chars().take(70).collect::<String>(), sug.join(" | ").chars().take(80).collect::<String>());
        }
    }
}
