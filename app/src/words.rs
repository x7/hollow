const CLASSIC: &str = include_str!("../assets/words/classic-en.txt");
const POLYSEED: &str = include_str!("../assets/words/polyseed-en.txt");

pub fn suggest(classic: bool, typed: &str, max: usize) -> Vec<&'static str> {
    let typed = typed.trim();
    if typed.len() < 2 || !typed.is_ascii() {
        return Vec::new();
    }

    let list = crate::theme::pick(classic, CLASSIC, POLYSEED);
    let fits = |word: &&str| word.get(..typed.len()).is_some_and(|start| start.eq_ignore_ascii_case(typed));
    let found: Vec<&str> = list.lines().filter(fits).take(max).collect();
    let finished = found.len() == 1 && found[0].len() == typed.len();

    crate::theme::pick(finished, Vec::new(), found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_complete() {
        assert_eq!(CLASSIC.lines().count(), 1626);
        assert_eq!(POLYSEED.lines().count(), 2048);
        let seed = hollow_core::keys::Mnemonic::generate();
        assert!(seed.words.split_whitespace().all(|word| POLYSEED.lines().any(|known| known == word)));
    }

    #[test]
    fn suggestions_follow_the_prefix() {
        assert_eq!(suggest(false, "ABA", 5), ["abandon"]);
        assert_eq!(suggest(true, "abd", 5), ["abducts"]);
        assert_eq!(suggest(false, "act", 5), ["act", "action", "actor", "actress", "actual"]);
        assert!(suggest(false, "abandon", 5).is_empty());
        assert!(suggest(false, "a", 5).is_empty());
        assert!(suggest(false, "qqq", 5).is_empty());
    }
}
