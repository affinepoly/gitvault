//! Domain name helpers: IDNA to ASCII (punycode), the public suffix port and
//! `Page::ProtectedDomain.parent_domain_of`.

/// The public suffix list (legacy `PublicSuffix` gem) and the homograph
/// detector (`HomographDetector`). A port: a production adapter loads the
/// full list.
pub trait DomainNames: Send + Sync {
    /// The public suffix of `domain` (`PublicSuffix.parse(domain).tld`), or
    /// `None` when the name does not parse (`PublicSuffix::DomainInvalid`).
    fn public_suffix(&self, domain: &str) -> Option<String>;

    /// `HomographDetector.homograph_attack?` on the unicode form.
    fn homograph(&self, domain: &str) -> bool;

    /// `PublicSuffix.parse(domain).domain`: the registrable domain
    /// (one label plus the suffix).
    fn registrable_domain(&self, domain: &str) -> Option<String> {
        let suffix = self.public_suffix(domain)?;
        let rest = domain.strip_suffix(&suffix)?.strip_suffix('.')?;
        let label = rest.rsplit('.').next().filter(|l| !l.is_empty())?;
        Some(format!("{label}.{suffix}"))
    }

    /// `PublicSuffix.parse(name).trd`: the labels left of the registrable domain.
    fn subdomain_part(&self, domain: &str) -> Option<String> {
        let reg = self.registrable_domain(domain)?;
        Some(domain.strip_suffix(&reg).map(|s| s.trim_end_matches('.').to_owned()).unwrap_or_default())
    }

    /// `PublicSuffix.valid?(name)`.
    fn valid(&self, domain: &str) -> bool {
        self.registrable_domain(domain).is_some()
    }
}

/// A suffix list with the default `*` rule (the last label) plus listed
/// multi-label suffixes, longest match first. Homographs are labels mixing
/// ASCII letters with non-ASCII letters, a stand-in for the legacy detector.
#[derive(Clone, Debug, Default)]
pub struct SimpleDomainNames {
    pub multi_label_suffixes: Vec<String>,
}

impl SimpleDomainNames {
    pub fn with_suffixes(s: &[&str]) -> Self {
        Self { multi_label_suffixes: s.iter().map(|s| s.to_string()).collect() }
    }
}

impl DomainNames for SimpleDomainNames {
    fn public_suffix(&self, domain: &str) -> Option<String> {
        let d = domain.trim_end_matches('.');
        if d.is_empty() || d.split('.').any(str::is_empty) {
            return None;
        }
        let best = self
            .multi_label_suffixes
            .iter()
            .filter(|s| d.ends_with(&format!(".{s}")) || d == s.as_str())
            .max_by_key(|s| s.len());
        let suffix = match best {
            Some(s) => s.clone(),
            None => d.rsplit('.').next()?.to_owned(),
        };
        // A bare suffix has no registrable domain.
        if suffix == d {
            return None;
        }
        Some(suffix)
    }

    fn homograph(&self, domain: &str) -> bool {
        domain.split('.').any(|l| l.chars().any(|c| c.is_ascii_alphabetic()) && !l.is_ascii())
    }
}

/// `Page::ProtectedDomain.parent_domain_of` (`protected_domain.rb:338`).
pub fn parent_domain_of(names: &dyn DomainNames, domain: Option<&str>) -> Option<String> {
    let domain = domain?;
    let suffix = names.public_suffix(domain)?;
    let reg = names.registrable_domain(domain)?;
    if reg == domain {
        return None;
    }
    let parts: Vec<&str> = domain.split('.').collect();
    let joined = parts[1..].join(".");
    if joined == suffix {
        return Some(reg);
    }
    Some(joined)
}

const BASE: u32 = 36;
const T_MIN: u32 = 1;
const T_MAX: u32 = 26;
const SKEW: u32 = 38;
const DAMP: u32 = 700;
const INITIAL_BIAS: u32 = 72;
const INITIAL_N: u32 = 128;

fn adapt(mut delta: u32, num_points: u32, first: bool) -> u32 {
    delta = if first { delta / DAMP } else { delta / 2 };
    delta += delta / num_points;
    let mut k = 0;
    while delta > ((BASE - T_MIN) * T_MAX) / 2 {
        delta /= BASE - T_MIN;
        k += BASE;
    }
    k + (((BASE - T_MIN + 1) * delta) / (delta + SKEW))
}

fn digit(d: u32) -> char {
    (if d < 26 { b'a' + d as u8 } else { b'0' + (d - 26) as u8 }) as char
}

/// RFC 3492 punycode encoding of one label. `None` on overflow.
pub fn punycode_encode(input: &str) -> Option<String> {
    let chars: Vec<u32> = input.chars().map(|c| c as u32).collect();
    let mut out: String = input.chars().filter(char::is_ascii).collect();
    let basic = out.len() as u32;
    let mut h = basic;
    if basic > 0 {
        out.push('-');
    }
    let (mut n, mut delta, mut bias) = (INITIAL_N, 0u32, INITIAL_BIAS);
    while (h as usize) < chars.len() {
        let m = *chars.iter().filter(|&&c| c >= n).min()?;
        delta = delta.checked_add((m - n).checked_mul(h + 1)?)?;
        n = m;
        for &c in &chars {
            if c < n {
                delta = delta.checked_add(1)?;
            }
            if c == n {
                let mut q = delta;
                let mut k = BASE;
                loop {
                    let t = if k <= bias {
                        T_MIN
                    } else if k >= bias + T_MAX {
                        T_MAX
                    } else {
                        k - bias
                    };
                    if q < t {
                        break;
                    }
                    out.push(digit(t + (q - t) % (BASE - t)));
                    q = (q - t) / (BASE - t);
                    k += BASE;
                }
                out.push(digit(q));
                bias = adapt(delta, h + 1, h == basic);
                delta = 0;
                h += 1;
            }
        }
        delta += 1;
        n += 1;
    }
    Some(out)
}

/// `Addressable::IDNA.to_ascii`: each non-ASCII label lowercased and
/// punycoded with the `xn--` prefix. (Unicode normalization is not applied.)
pub fn to_ascii(domain: &str) -> String {
    domain
        .split('.')
        .map(|l| {
            if l.is_ascii() {
                l.to_owned()
            } else {
                let lower = l.to_lowercase();
                match punycode_encode(&lower) {
                    Some(p) => format!("xn--{p}"),
                    None => lower,
                }
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn punycode_vectors() {
        assert_eq!(to_ascii("bücher.example"), "xn--bcher-kva.example");
        assert_eq!(to_ascii("münchen.de"), "xn--mnchen-3ya.de");
        assert_eq!(to_ascii("example.com"), "example.com");
    }

    #[test]
    fn parent_domains() {
        let n = SimpleDomainNames::with_suffixes(&["co.uk"]);
        assert_eq!(parent_domain_of(&n, Some("example.com")), None);
        assert_eq!(parent_domain_of(&n, Some("www.example.com")), Some("example.com".into()));
        assert_eq!(parent_domain_of(&n, Some("a.b.example.co.uk")), Some("b.example.co.uk".into()));
        assert_eq!(parent_domain_of(&n, Some("www.example.co.uk")), Some("example.co.uk".into()));
        assert_eq!(parent_domain_of(&n, Some("com")), None);
        assert_eq!(n.subdomain_part("a.b.example.com"), Some("a.b".into()));
        assert!(n.valid("example.com"));
        assert!(!n.valid("com"));
    }
}
