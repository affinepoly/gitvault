//! Small string helpers matching ActiveSupport behaviour where legacy relies on it.

/// `GitVault::UTF8.valid_unicode3?`: no code points above U+FFFF.
pub(crate) fn unicode3(s: &str) -> bool {
    s.chars().all(|c| (c as u32) <= 0xFFFF)
}

/// `Array#to_sentence` with the default connectors.
pub(crate) fn to_sentence(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

/// `"word".pluralize(count)` for the handful of words legacy pluralizes here.
pub(crate) fn pluralize(word: &str, count: usize) -> String {
    if count == 1 {
        return word.to_owned();
    }
    match word {
        "is" => "are".into(),
        "has" => "have".into(),
        "was" => "were".into(),
        w => format!("{w}s"),
    }
}
