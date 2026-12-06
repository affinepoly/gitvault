//! Static catalogs vendored from the legacy repository: licenses
//! (`licensee` 9.18.0 / choosealicense.com), gitignore templates
//! (`vendor/gitignore`), codes of conduct (`coconductor` 0.10.1), emoji
//! (`gemoji` 4.1.0 plus `config/initializers/gemoji.rb`) and the zen
//! phrases (`lib/github/config/octocat.rb`).
//!
//! `data/licenses.json` is the YAML front matter and body of each
//! `_licenses/*.txt`, converted once; `data/emojis.tsv` is `alias`,
//! `image_filename` and the character, sorted by alias.

use std::sync::OnceLock;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Deserialize;

pub use crate::gitignore_data::TEMPLATES as GITIGNORE_TEMPLATES;

// ------------------------------------------------------------ licenses

/// `Licensee::DOMAIN`.
pub const CHOOSEALICENSE: &str = "http://choosealicense.com";

/// One license (`Licensee::License` with `LicenseMeta`).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct License {
    pub key: String,
    pub title: Option<String>,
    pub spdx_id: Option<String>,
    pub description: Option<String>,
    pub how: Option<String>,
    pub permissions: Vec<String>,
    pub conditions: Vec<String>,
    pub limitations: Vec<String>,
    pub featured: bool,
    pub hidden: bool,
    pub body: String,
}

/// `Licensee::License::PSEUDO_LICENSES`.
pub const PSEUDO_LICENSES: &[&str] = &["other", "no-license"];

/// What a repository serializer shows of a license (`license_hash`
/// without `full`), including the pseudo licenses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LicenseSummary {
    pub key: String,
    pub name: String,
    pub spdx_id: String,
    pub pseudo_license: bool,
    pub node_id: String,
}

fn licenses() -> &'static [License] {
    static L: OnceLock<Vec<License>> = OnceLock::new();
    L.get_or_init(|| serde_json::from_str(include_str!("../data/licenses.json")).expect("licenses.json"))
}

impl License {
    /// `License#name`: the title, else the SPDX id.
    pub fn name(&self) -> String {
        self.title.clone().or_else(|| self.spdx_id.clone()).unwrap_or_default()
    }

    /// `License#url`, the `html_url` of the API.
    pub fn html_url(&self) -> String {
        format!("{CHOOSEALICENSE}/licenses/{}/", self.key)
    }
}

/// `License.all(featured:)`: visible (non-hidden) licenses sorted by key,
/// optionally only (non-)featured ones (`licensee/license.rb:20-36`).
pub fn all_licenses(featured: Option<bool>) -> Vec<&'static License> {
    let mut v: Vec<&License> = licenses().iter().filter(|l| !l.hidden).collect();
    v.sort_by(|a, b| a.key.cmp(&b.key));
    if let Some(f) = featured {
        v.retain(|l| l.featured == f);
    }
    v
}

/// `License.find_by_key(key, hidden: true, psuedo: false)`
/// (`app/api/licenses.rb:7-10`).
pub fn find_license(key: &str) -> Option<&'static License> {
    let key = key.to_lowercase();
    licenses().iter().find(|l| l.key == key)
}

/// The `L` global id: template `[:l, :license_key]`
/// (`app/platform/objects/license.rb:23-25`).
pub fn license_node_id(key: &str) -> String {
    let mut buf = vec![0x92, 0x00];
    let b = key.as_bytes();
    match b.len() {
        0..=31 => buf.push(0xa0 | b.len() as u8),
        32..=0xff => buf.extend_from_slice(&[0xd9, b.len() as u8]),
        _ => {
            buf.push(0xda);
            buf.extend_from_slice(&(b.len() as u16).to_be_bytes());
        }
    }
    buf.extend_from_slice(b);
    format!("L_{}", URL_SAFE_NO_PAD.encode(buf))
}

/// The summary for a detected license key, including `other` and
/// `no-license` (`License.find(key)` with hidden licenses). Shared with
/// repository serializers and the repository license endpoint.
pub fn license_summary(key: &str) -> Option<LicenseSummary> {
    let key = key.to_lowercase();
    if PSEUDO_LICENSES.contains(&key.as_str()) {
        let mut name = key.replace('-', " ");
        if let Some(first) = name.get(..1) {
            name = first.to_uppercase() + &name[1..];
        }
        let spdx = if key == "other" { "NOASSERTION" } else { "NONE" };
        return Some(LicenseSummary { node_id: license_node_id(&key), key, name, spdx_id: spdx.into(), pseudo_license: true });
    }
    let l = find_license(&key)?;
    Some(LicenseSummary {
        key: l.key.clone(),
        name: l.name(),
        spdx_id: l.spdx_id.clone().unwrap_or_default(),
        pseudo_license: false,
        node_id: license_node_id(&l.key),
    })
}

// ------------------------------------------------------------ gitignore

/// `Gitignore.templates`: the names, sorted.
pub fn gitignore_names() -> Vec<&'static str> {
    GITIGNORE_TEMPLATES.iter().map(|(n, _)| *n).collect()
}

/// `Gitignore.template(name)`: exact, case-sensitive name.
pub fn gitignore_template(name: &str) -> Option<&'static str> {
    GITIGNORE_TEMPLATES.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
}

// ------------------------------------------------------------ codes of conduct

/// A code of conduct as the API shows it (`CodeOfConduct`,
/// `packages/community_and_safety/app/models/code_of_conduct.rb`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeOfConduct {
    /// `legacy_key`: the family with `_` for `-`, or `none`.
    pub key: String,
    /// `name_without_version`.
    pub name: String,
    /// `None` for the pseudo codes.
    pub body: Option<String>,
}

/// The newest English version of each family (`latest_in_family`).
const COC_FAMILIES: &[(&str, &str)] = &[
    ("citizen-code-of-conduct", include_str!("../data/codes_of_conduct/citizen-code-of-conduct.md")),
    ("contributor-covenant", include_str!("../data/codes_of_conduct/contributor-covenant.md")),
    ("django", include_str!("../data/codes_of_conduct/django.md")),
    ("geek-feminism", include_str!("../data/codes_of_conduct/geek-feminism.md")),
    ("go", include_str!("../data/codes_of_conduct/go.md")),
    ("no-code-of-conduct", include_str!("../data/codes_of_conduct/no-code-of-conduct.md")),
];

/// `CodeOfConduct::RECOMMENDED`.
const RECOMMENDED: &[&str] = &["django", "contributor-covenant"];

/// `name_without_version`: the family's words capitalized.
fn coc_name(family: &str) -> String {
    family
        .split('-')
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `parts.last` of the `+++`-separated file, stripped.
fn coc_body(raw: &str) -> String {
    raw.split("+++").map(str::trim).last().unwrap_or("").to_owned()
}

fn coc(family: &str, raw: &str) -> CodeOfConduct {
    CodeOfConduct { key: family.replace('-', "_"), name: coc_name(family), body: Some(coc_body(raw)) }
}

/// `CodeOfConduct.recommended`: the recommended families, sorted by name,
/// reversed.
pub fn recommended_codes_of_conduct() -> Vec<CodeOfConduct> {
    let mut v: Vec<CodeOfConduct> =
        COC_FAMILIES.iter().filter(|(f, _)| RECOMMENDED.contains(f)).map(|(f, raw)| coc(f, raw)).collect();
    v.sort_by(|a, b| b.name.cmp(&a.name));
    v
}

/// `CodeOfConduct.find_by_key(key)`: `_` becomes `-`; `none` and `other`
/// are pseudo codes without a body.
pub fn find_code_of_conduct(key: &str) -> Option<CodeOfConduct> {
    let family = key.replace('_', "-");
    if family == "none" || family == "other" {
        return Some(CodeOfConduct { key: family.clone(), name: coc_name(&family), body: None });
    }
    COC_FAMILIES.iter().find(|(f, _)| *f == family).map(|(f, raw)| coc(f, raw))
}

// ------------------------------------------------------------ emoji

/// `(alias, image_filename)` sorted by alias (`GitVault::Emoji.each_by_alias`).
pub fn emojis() -> &'static [(String, String)] {
    static E: OnceLock<Vec<(String, String)>> = OnceLock::new();
    E.get_or_init(|| {
        include_str!("../data/emojis.tsv")
            .lines()
            .filter_map(|l| {
                let mut p = l.split('\t');
                Some((p.next()?.to_owned(), p.next()?.to_owned()))
            })
            .collect()
    })
}

// ------------------------------------------------------------ zen and octocat

/// `GitVault::Config::Octocat::ZEN_PHRASES`.
pub const ZEN_PHRASES: &[&str] = &[
    "Responsive is better than fast.",
    "It's not fully shipped until it's fast.",
    "Accessible for all.",
    "Anything added dilutes everything else.",
    "Practicality beats purity.",
    "Approachable is better than simple.",
    "Mind your words, they are important.",
    "Speak like a human.",
    "Half measures are as bad as nothing at all.",
    "Encourage flow.",
    "Non-blocking is better than blocking.",
    "Favor focus over features.",
    "Avoid administrative distraction.",
    "Design for failure.",
    "Keep it logically awesome.",
];

/// `GitVault.octocat(text)` (`lib/github/config/octocat.rb:7-35`): the
/// mascot with a speech balloon. The art is the legacy drawing; the
/// endpoint keeps its legacy path and media type.
pub fn octocat(text: &str) -> String {
    let n = text.chars().count();
    let top = "_".repeat(n);
    let spaces = " ".repeat(n);
    let bottom = "_".repeat(n.saturating_sub(2));
    format!(
        "\n               MMM.           .MMM\n               MMMMMMMMMMMMMMMMMMM\n               MMMMMMMMMMMMMMMMMMM      _{top}_\n              MMMMMMMMMMMMMMMMMMMMM    | {spaces} |\n             MMMMMMMMMMMMMMMMMMMMMMM   | {text} |\n            MMMMMMMMMMMMMMMMMMMMMMMM   |_   {bottom}|\n            MMMM::- -:::::::- -::MMMM    |/\n             MM~:~ 00~:::::~ 00~:~MM\n        .. MMMMM::.00:::+:::.00::MMMMM ..\n              .MM::::: ._. :::::MM.\n                 MMMM;:::::;MMMM\n          -MM        MMMMMMM\n          ^  M+     MMMMMMMMM\n              MMMMMMM MM MM MM\n                   MM MM MM MM\n                   MM MM MM MM\n                .~~MM~MM~MM~MM~~.\n             ~~~~MM:~MM~~~MM~:MM~~~~\n            ~~~~~~==~==~~~==~==~~~~~~\n             ~~~~~~==~==~==~==~~~~~~\n                 :~==~==~==~==~~\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licenses_match_licensee() {
        let keys: Vec<&str> = all_licenses(None).iter().map(|l| l.key.as_str()).collect();
        assert_eq!(
            keys,
            ["agpl-3.0", "apache-2.0", "bsd-2-clause", "bsd-3-clause", "bsl-1.0", "cc0-1.0", "epl-2.0", "gpl-2.0", "gpl-3.0", "lgpl-2.1", "mit", "mpl-2.0", "unlicense"]
        );
        let featured: Vec<&str> = all_licenses(Some(true)).iter().map(|l| l.key.as_str()).collect();
        assert_eq!(featured, ["apache-2.0", "gpl-3.0", "mit"]);
        let mit = find_license("MIT").unwrap();
        assert_eq!(mit.name(), "MIT License");
        assert!(mit.body.starts_with("MIT License\n\nCopyright (c) [year] [fullname]"));
        assert!(find_license("0bsd").is_some(), "hidden licenses are found by key");
        assert!(find_license("other").is_none());
        let other = license_summary("other").unwrap();
        assert_eq!((other.name.as_str(), other.spdx_id.as_str(), other.pseudo_license), ("Other", "NOASSERTION", true));
        assert_eq!(license_summary("no-license").unwrap().name, "No license");
        assert_eq!(license_node_id("mit"), "L_kgCjbWl0");
    }

    #[test]
    fn codes_of_conduct() {
        let names: Vec<String> = recommended_codes_of_conduct().into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Django", "Contributor Covenant"]);
        let cc = find_code_of_conduct("contributor_covenant").unwrap();
        assert_eq!(cc.key, "contributor_covenant");
        assert!(cc.body.unwrap().starts_with("# Contributor Covenant Code of Conduct"));
        assert_eq!(find_code_of_conduct("none").unwrap().body, None);
        assert!(find_code_of_conduct("nope").is_none());
    }

    #[test]
    fn others() {
        assert_eq!(gitignore_names().len(), 161);
        assert!(gitignore_template("Rust").is_some());
        assert!(gitignore_template("rust").is_none());
        let e = emojis();
        assert_eq!(e[0], ("+1".to_owned(), "unicode/1f44d.png".to_owned()));
        assert!(e.iter().any(|(a, f)| a == "shipit" && f == "shipit.png"));
        let o = octocat("Hi");
        assert!(o.contains("      _" .to_owned().as_str()) && o.contains("| Hi |") && o.contains("|_   |"));
    }
}
