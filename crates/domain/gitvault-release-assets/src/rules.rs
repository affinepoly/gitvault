//! Model rules of `ReleaseAsset` and `Storage::Uploadable`.

use crate::{
    AssetState, ModelError, ReleaseAsset, BAD_CONTENT_TYPE, DOWNLOAD_CONTENT_TYPE, MAX_NAME_CHARS,
    MAX_SIZE_EXCLUSIVE, UPLOADED_ASSET_LIMIT,
};

// ------------------------------------------------------------- names

/// `I18n::Backend::Transliterator::HashTransliterator::DEFAULT_APPROXIMATIONS`
/// (vendored i18n gem), used by `ActiveSupport::Inflector.transliterate`.
const APPROXIMATIONS: &[(char, &str)] = &[
    ('À', "A"), ('Á', "A"), ('Â', "A"), ('Ã', "A"), ('Ä', "A"), ('Å', "A"), ('Æ', "AE"),
    ('Ç', "C"), ('È', "E"), ('É', "E"), ('Ê', "E"), ('Ë', "E"), ('Ì', "I"), ('Í', "I"),
    ('Î', "I"), ('Ï', "I"), ('Ð', "D"), ('Ñ', "N"), ('Ò', "O"), ('Ó', "O"), ('Ô', "O"),
    ('Õ', "O"), ('Ö', "O"), ('×', "x"), ('Ø', "O"), ('Ù', "U"), ('Ú', "U"), ('Û', "U"),
    ('Ü', "U"), ('Ý', "Y"), ('Þ', "Th"), ('ß', "ss"), ('ẞ', "SS"), ('à', "a"),
    ('á', "a"), ('â', "a"), ('ã', "a"), ('ä', "a"), ('å', "a"), ('æ', "ae"), ('ç', "c"),
    ('è', "e"), ('é', "e"), ('ê', "e"), ('ë', "e"), ('ì', "i"), ('í', "i"), ('î', "i"),
    ('ï', "i"), ('ð', "d"), ('ñ', "n"), ('ò', "o"), ('ó', "o"), ('ô', "o"), ('õ', "o"),
    ('ö', "o"), ('ø', "o"), ('ù', "u"), ('ú', "u"), ('û', "u"), ('ü', "u"), ('ý', "y"),
    ('þ', "th"), ('ÿ', "y"), ('Ā', "A"), ('ā', "a"), ('Ă', "A"), ('ă', "a"), ('Ą', "A"),
    ('ą', "a"), ('Ć', "C"), ('ć', "c"), ('Ĉ', "C"), ('ĉ', "c"), ('Ċ', "C"), ('ċ', "c"),
    ('Č', "C"), ('č', "c"), ('Ď', "D"), ('ď', "d"), ('Đ', "D"), ('đ', "d"), ('Ē', "E"),
    ('ē', "e"), ('Ĕ', "E"), ('ĕ', "e"), ('Ė', "E"), ('ė', "e"), ('Ę', "E"), ('ę', "e"),
    ('Ě', "E"), ('ě', "e"), ('Ĝ', "G"), ('ĝ', "g"), ('Ğ', "G"), ('ğ', "g"), ('Ġ', "G"),
    ('ġ', "g"), ('Ģ', "G"), ('ģ', "g"), ('Ĥ', "H"), ('ĥ', "h"), ('Ħ', "H"), ('ħ', "h"),
    ('Ĩ', "I"), ('ĩ', "i"), ('Ī', "I"), ('ī', "i"), ('Ĭ', "I"), ('ĭ', "i"), ('Į', "I"),
    ('į', "i"), ('İ', "I"), ('ı', "i"), ('Ĳ', "IJ"), ('ĳ', "ij"), ('Ĵ', "J"), ('ĵ', "j"),
    ('Ķ', "K"), ('ķ', "k"), ('ĸ', "k"), ('Ĺ', "L"), ('ĺ', "l"), ('Ļ', "L"), ('ļ', "l"),
    ('Ľ', "L"), ('ľ', "l"), ('Ŀ', "L"), ('ŀ', "l"), ('Ł', "L"), ('ł', "l"), ('Ń', "N"),
    ('ń', "n"), ('Ņ', "N"), ('ņ', "n"), ('Ň', "N"), ('ň', "n"), ('ŉ', "'n"), ('Ŋ', "NG"),
    ('ŋ', "ng"), ('Ō', "O"), ('ō', "o"), ('Ŏ', "O"), ('ŏ', "o"), ('Ő', "O"), ('ő', "o"),
    ('Œ', "OE"), ('œ', "oe"), ('Ŕ', "R"), ('ŕ', "r"), ('Ŗ', "R"), ('ŗ', "r"), ('Ř', "R"),
    ('ř', "r"), ('Ś', "S"), ('ś', "s"), ('Ŝ', "S"), ('ŝ', "s"), ('Ş', "S"), ('ş', "s"),
    ('Š', "S"), ('š', "s"), ('Ţ', "T"), ('ţ', "t"), ('Ť', "T"), ('ť', "t"), ('Ŧ', "T"),
    ('ŧ', "t"), ('Ũ', "U"), ('ũ', "u"), ('Ū', "U"), ('ū', "u"), ('Ŭ', "U"), ('ŭ', "u"),
    ('Ů', "U"), ('ů', "u"), ('Ű', "U"), ('ű', "u"), ('Ų', "U"), ('ų', "u"), ('Ŵ', "W"),
    ('ŵ', "w"), ('Ŷ', "Y"), ('ŷ', "y"), ('Ÿ', "Y"), ('Ź', "Z"), ('ź', "z"), ('Ż', "Z"),
    ('ż', "z"), ('Ž', "Z"), ('ž', "z"),
];

/// `ActiveSupport::Inflector.transliterate(name)`: known Latin letters are
/// approximated, every other non-ASCII character becomes `?`. Legacy first
/// NFC-normalizes the string; decomposed input (a letter followed by a
/// combining mark) is not composed here, so the mark becomes `?`.
pub fn transliterate(s: &str) -> String {
    if s.is_ascii() {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii() {
            out.push(c);
        } else if let Some((_, r)) = APPROXIMATIONS.iter().find(|(k, _)| *k == c) {
            out.push_str(r);
        } else {
            out.push('?');
        }
    }
    out
}

fn allowed_name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'+' | b'@')
}

/// `Uploadable#sanitize_file_name` (`uploadable.rb:356-381`): Rails'
/// `parameterize` with `.` as the separator, case kept, `+` and `@` kept.
pub fn sanitize_file_name(name: &str) -> String {
    let mut value = transliterate(name);
    // Stripped all non-ascii characters, provide default name.
    if value.starts_with('.') {
        value = format!("default{value}");
    }
    // Replace runs of special characters with the separator; collapse runs
    // of separators (the separator itself is a special character, so both
    // gsubs end in the same single pass).
    let mut out = String::with_capacity(value.len());
    let mut in_run = false;
    for b in value.bytes() {
        if allowed_name_byte(b) {
            out.push(b as char);
            in_run = false;
        } else if !in_run {
            out.push('.');
            in_run = true;
        }
    }
    // Remove leading/trailing separator.
    let trimmed = out.strip_prefix('.').unwrap_or(&out);
    let trimmed = trimmed.strip_suffix('.').unwrap_or(trimmed);
    let mut value = trimmed.to_owned();
    // Just file extension left, add default name.
    if name != value && !value.contains('.') {
        value = format!("default.{value}");
    }
    value
}

/// `File.extname(name)` as Ruby (>= 2.7, non-Windows) computes it: the last
/// `.suffix` of the base name, ignoring leading dots; a trailing dot is `.`.
pub fn extname(name: &str) -> &str {
    let base = name.rsplit('/').next().unwrap_or(name);
    let stripped = base.trim_start_matches('.');
    match stripped.rfind('.') {
        Some(i) => &stripped[i..],
        None => "",
    }
}

/// `name_extension` (`uploadable.rb:224`).
pub fn name_extension(name: &str) -> String {
    extname(name).to_ascii_lowercase()
}

/// `BAD_EXTENSIONS` (`release_asset.rb:428`).
pub const BAD_EXTENSIONS: [&str; 2] = [".app", ".xcarchive"];

// ------------------------------------------------------------- downloads

/// `CONTENT_TYPE_OVERRIDES` (`release_asset.rb:405`), keyed by the case
/// sensitive extension as legacy looks it up.
fn content_type_override(name: &str) -> Option<&'static str> {
    match extname(name) {
        ".apk" => Some("application/vnd.android.package-archive"),
        ".xpi" => Some("application/x-xpinstall"),
        _ => None,
    }
}

/// `served_content_type` (`release_asset.rb:247`).
pub fn served_content_type(a: &ReleaseAsset) -> Option<&'static str> {
    content_type_override(&a.name)
}

/// `downloadable_content_type` (`release_asset.rb:236`), the API's
/// `content_type`.
pub fn downloadable_content_type(a: &ReleaseAsset) -> String {
    if let Some(t) = served_content_type(a) {
        t.to_owned()
    } else if !a.content_type.trim().is_empty() {
        a.content_type.clone()
    } else {
        DOWNLOAD_CONTENT_TYPE.to_owned()
    }
}

/// `storage_download_content_type` (`release_asset.rb:177`): what a download
/// is served as.
pub fn storage_download_content_type(a: &ReleaseAsset) -> &'static str {
    served_content_type(a).unwrap_or(DOWNLOAD_CONTENT_TYPE)
}

/// `served_content_disposition` (`release_asset.rb:251`).
pub fn served_content_disposition(a: &ReleaseAsset) -> String {
    let prefix = match extname(&a.name) {
        ".xpi" => "inline;",
        _ => "attachment;",
    };
    format!("{prefix} filename={}", a.name)
}

/// `CGI.escape`: form encoding, space as `+`.
pub fn cgi_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `permalink` (`release_asset.rb:264`): `<repo permalink>/releases/download/<tag>/<name>`,
/// each tag segment and the name `CGI.escape`d.
pub fn permalink(repo_permalink: &str, tag_name: &str, name: &str) -> String {
    let tag: Vec<String> = tag_name.split('/').map(cgi_escape).collect();
    format!("{repo_permalink}/releases/download/{}/{}", tag.join("/"), cgi_escape(name))
}

// ------------------------------------------------------------- validation

/// What validation needs besides the row.
#[derive(Clone, Debug, Default)]
pub struct ValidationContext<'a> {
    /// `on: :create` validations run.
    pub creating: bool,
    /// `release.immutable?`.
    pub release_immutable: bool,
    /// Every other asset row of the same release.
    pub siblings: &'a [ReleaseAsset],
    /// The stored name before this change; `None` on create.
    pub previous_name: Option<&'a str>,
    /// `deletion_candidates` policy attribute: ids that may be replaced.
    pub deletion_candidates: &'a [u64],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Validated {
    pub errors: Vec<ModelError>,
    /// `@replacing_asset`: a same-named row the save destroys first
    /// (`destroy_duplicate`, `release_asset.rb:470`).
    pub replacing: Option<u64>,
}

impl Validated {
    pub fn ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// `GitVault::UTF8.valid_unicode3?`: nothing above U+FFFF.
fn unicode3(s: &str) -> bool {
    s.chars().all(|c| (c as u32) <= 0xFFFF)
}

/// The validations of `release_asset.rb:26-39`, in declaration order.
/// Normalizes `content_type` the way `content_type_is_allowed` does. The
/// uploader access check (`:uploader_access`) is the endpoint's
/// `control_access :edit_release` and the storage blob check does not apply.
pub fn validate(a: &mut ReleaseAsset, ctx: &ValidationContext<'_>) -> Validated {
    let mut v = Validated::default();
    let err = |v: &mut Validated, f: &'static str, m: String| v.errors.push(ModelError::new(f, m));

    // extension_is_allowed (:428)
    if BAD_EXTENSIONS.contains(&name_extension(&a.name).as_str()) {
        err(&mut v, "name", "has a file extension that is not allowed".into());
    }
    // content_type_is_allowed (:419)
    if a.content_type.trim().is_empty() {
        a.content_type = DOWNLOAD_CONTENT_TYPE.to_owned();
    }
    a.content_type = a.content_type.trim().to_owned();
    if a.content_type == BAD_CONTENT_TYPE {
        err(&mut v, "content_type", format!("can't be {BAD_CONTENT_TYPE}"));
    }
    // name_is_unique (:435)
    if let Some(dup) = ctx.siblings.iter().filter(|s| s.id != a.id && s.name == a.name).min_by_key(|s| s.id) {
        // replace_duplicate? (:447)
        if ctx.deletion_candidates.contains(&dup.id) || dup.state == AssetState::Starter {
            v.replacing = Some(dup.id);
        } else {
            err(&mut v, "name", "has already been taken".into());
        }
    }
    // name, label: unicode3, length maximum 255 (:31-32)
    for (field, value) in [("name", Some(a.name.as_str())), ("label", a.label.as_deref())] {
        let Some(value) = value else { continue };
        if !unicode3(value) {
            err(&mut v, field, "doesn't accept 4-byte Unicode".into());
        }
        if value.chars().count() > MAX_NAME_CHARS {
            err(&mut v, field, format!("is too long (maximum is {MAX_NAME_CHARS} characters)"));
        }
    }
    // immutable_fields_cannot_be_changed (:380)
    if ctx.release_immutable && ctx.previous_name != Some(a.name.as_str()) {
        err(&mut v, "name", "cannot be changed when release is immutable".into());
    }
    // assets_per_release_limit, on: :create (:391)
    if ctx.creating && ctx.siblings.iter().filter(|s| s.id != a.id).count() >= UPLOADED_ASSET_LIMIT {
        err(&mut v, "file_count", format!("limited to {UPLOADED_ASSET_LIMIT} assets per release"));
    }
    // validates_numericality_of :size, >= 1, < 2.gigabytes (:39)
    if a.size < 1 {
        err(&mut v, "size", "must be greater than or equal to 1".into());
    } else if a.size >= MAX_SIZE_EXCLUSIVE {
        err(&mut v, "size", format!("must be less than {MAX_SIZE_EXCLUSIVE}"));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitvault_core::ids::RepoId;

    fn asset(id: u64, name: &str, state: AssetState) -> ReleaseAsset {
        ReleaseAsset {
            id,
            repo: RepoId::new(1).unwrap(),
            release_id: 1,
            name: name.into(),
            label: None,
            content_type: "application/zip".into(),
            size: 10,
            state,
            digest: None,
            blob_oid: None,
            uploader_id: 1,
            downloads: 0,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn sanitizes_like_uploadable() {
        assert_eq!(sanitize_file_name("foo.zip"), "foo.zip");
        assert_eq!(sanitize_file_name("my file (1).tar.gz"), "my.file.1.tar.gz");
        assert_eq!(sanitize_file_name("..hidden"), "default.hidden");
        assert_eq!(sanitize_file_name(".bashrc"), "default.bashrc");
        assert_eq!(sanitize_file_name("trailing."), "default.trailing");
        assert_eq!(sanitize_file_name("Résumé.pdf"), "Resume.pdf");
        assert_eq!(sanitize_file_name("日本語.txt"), "default.txt");
        assert_eq!(sanitize_file_name("日本"), "default.");
        assert_eq!(sanitize_file_name("a+b@c_d-e"), "a+b@c_d-e");
        assert_eq!(sanitize_file_name("no ext"), "no.ext");
        assert_eq!(sanitize_file_name("noext!"), "default.noext");
        assert_eq!(sanitize_file_name(""), "");
    }

    #[test]
    fn extnames() {
        assert_eq!(extname("a.tar.gz"), ".gz");
        assert_eq!(extname(".bashrc"), "");
        assert_eq!(extname("a."), ".");
        assert_eq!(extname("x.APP"), ".APP");
        assert_eq!(name_extension("x.APP"), ".app");
    }

    #[test]
    fn download_headers() {
        let mut a = asset(1, "x.xpi", AssetState::Uploaded);
        assert_eq!(served_content_disposition(&a), "inline; filename=x.xpi");
        assert_eq!(downloadable_content_type(&a), "application/x-xpinstall");
        a.name = "x.zip".into();
        assert_eq!(served_content_disposition(&a), "attachment; filename=x.zip");
        assert_eq!(downloadable_content_type(&a), "application/zip");
        assert_eq!(storage_download_content_type(&a), "application/octet-stream");
        assert_eq!(
            permalink("https://g.test/o/r", "v1.0/rc 1", "a b.zip"),
            "https://g.test/o/r/releases/download/v1.0/rc+1/a+b.zip"
        );
    }

    #[test]
    fn validations_in_order() {
        let siblings = vec![asset(1, "a.zip", AssetState::Uploaded), asset(2, "s.zip", AssetState::Starter)];
        let ctx = ValidationContext { creating: true, siblings: &siblings, ..Default::default() };

        let mut a = asset(0, "a.zip", AssetState::Starter);
        let v = validate(&mut a, &ctx);
        assert_eq!(v.errors, vec![ModelError::new("name", "has already been taken")]);

        let mut a = asset(0, "s.zip", AssetState::Starter);
        let v = validate(&mut a, &ctx);
        assert!(v.ok());
        assert_eq!(v.replacing, Some(2));

        let candidates = [1];
        let ctx2 = ValidationContext { deletion_candidates: &candidates, ..ctx.clone() };
        let mut a = asset(0, "a.zip", AssetState::Starter);
        assert_eq!(validate(&mut a, &ctx2).replacing, Some(1));

        let mut a = asset(0, "Foo.App", AssetState::Starter);
        a.content_type = format!(" {BAD_CONTENT_TYPE} ");
        a.size = 0;
        let v = validate(&mut a, &ctx);
        assert_eq!(
            v.errors,
            vec![
                ModelError::new("name", "has a file extension that is not allowed"),
                ModelError::new("content_type", "can't be application/x-www-form-urlencoded"),
                ModelError::new("size", "must be greater than or equal to 1"),
            ]
        );

        let mut a = asset(0, "b.zip", AssetState::Starter);
        a.content_type = "  ".into();
        a.label = Some("x".repeat(256));
        a.size = MAX_SIZE_EXCLUSIVE;
        let v = validate(&mut a, &ctx);
        assert_eq!(a.content_type, DOWNLOAD_CONTENT_TYPE);
        assert_eq!(
            v.errors,
            vec![
                ModelError::new("label", "is too long (maximum is 255 characters)"),
                ModelError::new("size", "must be less than 2147483648"),
            ]
        );

        let mut a = asset(0, "b\u{1F600}.zip", AssetState::Starter);
        let v = validate(&mut a, &ValidationContext { release_immutable: true, ..ctx.clone() });
        assert_eq!(
            v.errors,
            vec![
                ModelError::new("name", "doesn't accept 4-byte Unicode"),
                ModelError::new("name", "cannot be changed when release is immutable"),
            ]
        );
    }

    #[test]
    fn asset_limit_on_create_only() {
        let siblings: Vec<_> = (1..=UPLOADED_ASSET_LIMIT as u64).map(|i| asset(i, &format!("{i}.zip"), AssetState::Uploaded)).collect();
        let mut a = asset(0, "new.zip", AssetState::Starter);
        let v = validate(&mut a, &ValidationContext { creating: true, siblings: &siblings, ..Default::default() });
        assert_eq!(v.errors, vec![ModelError::new("file_count", "limited to 1000 assets per release")]);
        let mut a = asset(1, "1.zip", AssetState::Uploaded);
        let v = validate(&mut a, &ValidationContext { siblings: &siblings, previous_name: Some("1.zip"), ..Default::default() });
        assert!(v.ok());
    }
}
