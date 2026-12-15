// Where does Harper's memory go? (dev tool; prints RSS in MB)
fn rss() -> u64 {
    let o = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap();
    String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().unwrap() / 1024
}
fn main() {
    use harper_core::linting::{LintGroup, Linter};
    use harper_core::spell::FstDictionary;
    println!("start          {} MB", rss());
    let d = FstDictionary::curated();
    println!("+dictionary    {} MB", rss());
    let mut g = LintGroup::new_curated(d.clone(), harper_core::Dialect::American);
    println!("+lint group    {} MB", rss());
    let doc = harper_core::Document::new_plain_english_curated("this is an test of the the linter.");
    let n = g.lint(&doc).len();
    println!("+first lint    {} MB ({n} lints)", rss());
}
