//! Slugs. Team and enterprise slugs both start from ActiveSupport
//! `String#parameterize` (team.rb:796, business.rb:5103).

/// ActiveSupport `parameterize` with the default `-` separator:
/// transliterate to ASCII, replace runs of `[^a-z0-9\-_]` with `-`, collapse
/// `-{2,}`, strip one leading and trailing `-`, downcase.
///
/// Transliteration is partial: common Latin-1/Latin Extended-A letters are
/// mapped; any other non-ASCII character becomes `?` as in I18n's default
/// replacement, which the next step turns into a separator.
pub fn parameterize(s: &str) -> String {
    let mut ascii = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii() {
            ascii.push(c);
        } else {
            ascii.push_str(transliterate(c));
        }
    }
    let mut out = String::with_capacity(ascii.len());
    let mut in_bad = false;
    for c in ascii.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            out.push(c);
            in_bad = false;
        } else if !in_bad {
            out.push('-');
            in_bad = true;
        }
    }
    let mut collapsed = String::with_capacity(out.len());
    for c in out.chars() {
        if c == '-' && collapsed.ends_with('-') {
            continue;
        }
        collapsed.push(c);
    }
    let t = collapsed.strip_prefix('-').unwrap_or(&collapsed);
    let t = t.strip_suffix('-').unwrap_or(t);
    t.to_ascii_lowercase()
}

fn transliterate(c: char) -> &'static str {
    match c {
        'À'..='Å' => "A",
        'à'..='å' | 'ā' | 'ă' | 'ą' => "a",
        'Æ' => "AE",
        'æ' => "ae",
        'Ç' => "C",
        'ç' | 'ć' | 'č' => "c",
        'È'..='Ë' => "E",
        'è'..='ë' | 'ē' | 'ę' | 'ě' => "e",
        'Ì'..='Ï' => "I",
        'ì'..='ï' | 'ī' => "i",
        'Ð' => "D",
        'ð' => "d",
        'Ñ' => "N",
        'ñ' | 'ń' | 'ň' => "n",
        'Ò'..='Ö' | 'Ø' => "O",
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => "o",
        'Ù'..='Ü' => "U",
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => "u",
        'Ý' => "Y",
        'ý' | 'ÿ' => "y",
        'Þ' => "Th",
        'þ' => "th",
        'ß' => "ss",
        'Ł' => "L",
        'ł' => "l",
        'ś' | 'š' => "s",
        'Š' | 'Ś' => "S",
        'ź' | 'ż' | 'ž' => "z",
        'Ž' | 'Ź' | 'Ż' => "Z",
        _ => "?",
    }
}

/// Team slug generation (team.rb:795-807): `parameterize(name)`, `"team"` if
/// blank, then `base-1`, `base-2`, ... until `taken` returns false.
/// `taken` must ignore the team's own row (team.rb:814-818).
pub fn generate_team_slug(name: &str, mut taken: impl FnMut(&str) -> bool) -> String {
    let mut base = parameterize(name);
    if base.is_empty() {
        base = "team".to_string();
    }
    let mut candidate = base.clone();
    let mut index = 0u64;
    while taken(&candidate) {
        index += 1;
        candidate = format!("{base}-{index}");
    }
    candidate
}

/// `Business::MAX_SLUG_LENGTH` (business.rb:101).
pub const MAX_BUSINESS_SLUG_LENGTH: usize = 60;

/// `GitVault::DeniedBusinessSlugs` (config/initializers/denylist.rb:572-576).
pub const DENIED_BUSINESS_SLUGS: &[&str] = &["new", "team-sync", "trials"];

/// `GitVault.default_business_base_slug` outside single-business mode
/// (lib/github/config.rb:4626-4631).
pub const DEFAULT_BUSINESS_BASE_SLUG: &str = "enterprise";

/// `Business::SLUG_REGEX` `/\A[a-z0-9]+(-[a-z0-9]+)*\z/i` and length (business.rb:94, :535-539).
pub fn is_valid_business_slug_format(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= MAX_BUSINESS_SLUG_LENGTH
        && slug
            .split('-')
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// `Business#slug_reserved?` (business.rb:5117-5121), case-insensitive.
pub fn is_reserved_business_slug(slug: &str) -> bool {
    let lower = slug.to_ascii_lowercase();
    DENIED_BUSINESS_SLUGS.contains(&lower.as_str())
}

/// `Business.unique_slug` (business.rb:4835-4852): attempt 1 is `base`;
/// attempt n is `base` truncated to fit then `-n`. Gives up (legacy returns
/// `""`) at attempt 12, so returns `None`. `taken` must include deleted
/// businesses (`including_deleted`).
pub fn unique_business_slug(base: &str, mut taken: impl FnMut(&str) -> bool) -> Option<String> {
    for attempt in 1..12u32 {
        let candidate = if attempt == 1 {
            base.to_string()
        } else {
            let suffix = format!("-{attempt}");
            let keep = MAX_BUSINESS_SLUG_LENGTH - suffix.len();
            let prefix: String = base.chars().take(keep).collect();
            prefix + &suffix
        };
        if !taken(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// `Business#generate_slug` base (business.rb:5099-5106).
pub fn business_base_slug(name: &str) -> String {
    let p = parameterize(name);
    if p.is_empty() {
        DEFAULT_BUSINESS_BASE_SLUG.to_string()
    } else {
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameterize_matches_activesupport() {
        assert_eq!(parameterize("Ruby Team"), "ruby-team");
        assert_eq!(parameterize("ruby-team"), "ruby-team");
        assert_eq!(parameterize("  --Hello,, World!!-- "), "hello-world");
        assert_eq!(parameterize("snake_case"), "snake_case");
        assert_eq!(parameterize("Crème Brûlée"), "creme-brulee");
        assert_eq!(parameterize("日本"), "");
        assert_eq!(parameterize("a---b"), "a-b");
    }

    #[test]
    fn team_slug_fallback_and_suffix() {
        assert_eq!(generate_team_slug("!!!", |_| false), "team");
        let taken = ["ruby-team", "ruby-team-1"];
        assert_eq!(
            generate_team_slug("Ruby Team", |c| taken.contains(&c)),
            "ruby-team-2"
        );
    }

    #[test]
    fn business_slug_rules() {
        assert!(is_valid_business_slug_format("Acme-Corp1"));
        for bad in ["", "-a", "a-", "a--b", "a_b", &"a".repeat(61)] {
            assert!(!is_valid_business_slug_format(bad), "{bad}");
        }
        assert!(is_reserved_business_slug("NEW"));
        assert_eq!(business_base_slug("!!"), "enterprise");
    }

    #[test]
    fn unique_business_slug_truncates_and_gives_up() {
        let base = "x".repeat(60);
        let s = unique_business_slug(&base, |c| c == base).unwrap();
        assert_eq!(s, format!("{}-2", "x".repeat(58)));
        assert_eq!(unique_business_slug("a", |_| true), None);
    }
}
