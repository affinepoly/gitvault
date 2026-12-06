//! Gist validations (`packages/gists/app/models/gist.rb:225-239`, bodies at
//! `:1797-1932`) and the API's file parameter mapping (`data_to_contents`,
//! `app/api/gists.rb`).

use gitvault_core::refs::Oid;

use crate::files::MAX_DESCRIPTION_BYTESIZE;
use crate::model::GistFile;

/// Legacy `Gist::CONTENTS_EMPTY_MESSAGE` (`gist.rb:65`).
pub const CONTENTS_EMPTY_MESSAGE: &str = "can't be empty. Add at least one file with content before saving.";
/// `ensure_no_subdirectories` (`gist.rb:1852`).
pub const SUBDIRECTORY_MESSAGE: &str = "files can't be in subdirectories or include '/' in the name";
/// `gist.rb:1257`, `creator.rb` (Spokes "may contain up to").
pub const TOO_LARGE_MESSAGE: &str = "are too large and cannot be saved";

/// One `errors.add(attribute, message)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldError {
    pub attribute: String,
    pub message: String,
}

impl FieldError {
    pub fn new(attribute: &str, message: &str) -> Self {
        Self { attribute: attribute.into(), message: message.into() }
    }
}

/// A file's `content` parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Text(String),
    /// A JSON value that is not a string; `blank` follows Ruby `blank?`
    /// (`false`, `{}`, `[]` are blank).
    Other { blank: bool },
}

impl Content {
    fn is_blank(&self) -> bool {
        match self {
            Content::Text(s) => blank(s),
            Content::Other { blank } => *blank,
        }
    }
}

/// Ruby `String#blank?`: empty or whitespace only.
pub fn blank(s: &str) -> bool {
    s.chars().all(char::is_whitespace)
}

/// One entry of `contents` (`{ name:, value:, oid:, delete: }`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileInput {
    pub name: String,
    pub value: Option<Content>,
    /// The oid of the existing file this entry edits.
    pub oid: Option<Oid>,
    pub delete: bool,
}

impl FileInput {
    fn value_present(&self) -> bool {
        self.value.as_ref().is_some_and(|v| !v.is_blank())
    }
    fn value_blank(&self) -> bool {
        !self.value_present()
    }
}

/// A `files` entry of a request: `"name": { "filename": ..., "content": ... }`
/// or `"name": null`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileParam {
    pub key: String,
    pub filename: Option<String>,
    pub content: Option<Content>,
    /// The entry was `null`.
    pub null: bool,
}

/// `data_to_contents` (`app/api/gists.rb`). `existing` are the gist's
/// current files for an update. `None` when `files` is absent or empty
/// (`files.blank?`).
pub fn data_to_contents(files: &[FileParam], existing: Option<&[GistFile]>) -> Option<Vec<FileInput>> {
    if files.is_empty() {
        return None;
    }
    Some(
        files
            .iter()
            .map(|f| {
                let filename = if f.null { None } else { f.filename.clone() }.unwrap_or_else(|| f.key.clone());
                let mut input = FileInput {
                    name: filename.clone(),
                    value: if f.null { None } else { f.content.clone() },
                    oid: None,
                    delete: false,
                };
                let existing_file = existing.and_then(|ex| ex.iter().find(|e| e.name == f.key));
                if let Some(e) = existing_file {
                    input.oid = Some(e.oid.clone());
                    if input.value_blank() {
                        // Allow file renaming without specifying content.
                        if filename != f.key {
                            input.value = Some(Content::Text(String::from_utf8_lossy(&e.data).into_owned()));
                        } else {
                            input.delete = true;
                        }
                    }
                }
                input
            })
            .collect(),
    )
}

/// What the validations need besides `contents`.
#[derive(Clone, Debug)]
pub struct Context<'a> {
    /// `on: :create`.
    pub creating: bool,
    pub is_fork: bool,
    /// The description, when this save changes it (the bytesize validator
    /// only checks changed attributes).
    pub changed_description: Option<&'a str>,
    /// On create: whether the user has a verified email.
    pub verified_email: bool,
    /// On update: the gist's current file names.
    pub existing_names: &'a [String],
}

/// Runs the validations in their declaration order (`gist.rb:229-238`).
/// Every failure is reported, duplicates included, as ActiveModel does.
pub fn validate(ctx: &Context<'_>, contents: Option<&[FileInput]>) -> Vec<FieldError> {
    let mut errors = Vec::new();

    // validates :description, bytesize: { maximum: 1024 }
    if let Some(d) = ctx.changed_description {
        if d.len() > MAX_DESCRIPTION_BYTESIZE {
            errors.push(FieldError::new(
                "description",
                &format!("is too long (maximum is {} characters)", MAX_DESCRIPTION_BYTESIZE / 4),
            ));
        }
    }
    // ensure_user_has_verified_email (on: :create), gist.rb:1797
    if ctx.creating && !ctx.verified_email {
        errors.push(FieldError::new("user", "must have a verified email"));
    }
    // ensure_valid_file_information: the API always builds hashes in an
    // array, so it cannot fail here.

    if let Some(contents) = contents {
        // ensure_unique_filenames, gist.rb:1834
        let names: Vec<&str> = contents.iter().filter(|f| f.value_present()).map(|f| f.name.as_str()).collect();
        if names.iter().any(|n| !blank(n) && names.iter().filter(|m| *m == n).count() > 1) {
            errors.push(FieldError::new("contents", "must have unique filenames"));
        }
        // ensure_no_subdirectories, gist.rb:1848
        if contents.iter().any(|f| f.name.contains('/')) {
            errors.push(FieldError::new("contents", SUBDIRECTORY_MESSAGE));
        }
    }

    // ensure_files_present, gist.rb:1874
    if ctx.creating {
        if !ctx.is_fork && contents.is_none_or(|c| c.is_empty()) {
            errors.push(FieldError::new("contents", CONTENTS_EMPTY_MESSAGE));
        }
    } else if let Some(contents) = contents {
        // ensure_update_leaves_files, gist.rb:1890
        let mut remaining: Vec<&str> = ctx.existing_names.iter().map(String::as_str).collect();
        let mut deleted: Vec<&str> = Vec::new();
        for f in contents {
            if f.delete {
                deleted.push(&f.name);
            } else if !remaining.contains(&f.name.as_str()) {
                remaining.push(&f.name);
            }
        }
        if remaining.iter().all(|n| deleted.contains(n)) {
            errors.push(FieldError::new("contents", CONTENTS_EMPTY_MESSAGE));
        }
    }

    if let Some(contents) = contents {
        // ensure_files_have_content, gist.rb:1915
        if contents.iter().any(|f| f.oid.is_none() && f.value_blank()) {
            errors.push(FieldError::new("contents", CONTENTS_EMPTY_MESSAGE));
        }
        // ensure_file_contents_are_strings, gist.rb:1927
        if contents.iter().any(|f| matches!(f.value, Some(Content::Other { .. }))) {
            errors.push(FieldError::new("contents", "must have non-empty string data"));
        }
        // ensure_valid_paths, gist.rb:1862
        if contents.iter().any(|f| !blank(&f.name) && validate_path(&f.name).is_some()) {
            errors.push(FieldError::new("Whoops,", "files can't contain malformed path components."));
        }
    }
    errors
}

/// `GitVault::GitFile.validate_path` (`lib/github/git_file.rb:54`).
pub fn validate_path(path: &str) -> Option<&'static str> {
    if blank(path) {
        return Some("cannot be blank");
    }
    if path.starts_with('/') {
        return Some("cannot start with a slash");
    }
    if path.ends_with('/') {
        return Some("cannot end with a slash");
    }
    if path.split('/').any(|c| !validate_component(c)) {
        return Some("contains a malformed path component");
    }
    None
}

/// `GitFile.validate_component` (`lib/github/git_file.rb:14`).
fn validate_component(comp: &str) -> bool {
    const IGNORED: [u32; 16] = [
        0x200c, 0x200d, 0x200e, 0x200f, 0x202a, 0x202b, 0x202c, 0x202d, 0x202e, 0x206a, 0x206b, 0x206c, 0x206d,
        0x206e, 0x206f, 0xfeff,
    ];
    if comp.is_empty() {
        return false;
    }
    let lower = comp.to_lowercase();
    if [".git", ".", ".."].contains(&lower.as_str()) {
        return false;
    }
    if !comp.is_ascii() {
        let folded: String = lower.chars().filter(|c| !IGNORED.contains(&(*c as u32))).collect();
        if folded == ".git" {
            return false;
        }
    }
    let rest = strip_prefix_ci(comp, ".git").or_else(|| strip_prefix_ci(comp, "GIT~1"));
    if let Some(rest) = rest {
        if rest.starts_with('\\') || rest.chars().all(|c| c == ' ' || c == '.') {
            return false;
        }
    }
    true
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, value: Option<&str>) -> FileInput {
        FileInput { name: name.into(), value: value.map(|v| Content::Text(v.into())), oid: None, delete: false }
    }

    fn create_ctx() -> Context<'static> {
        Context { creating: true, is_fork: false, changed_description: None, verified_email: true, existing_names: &[] }
    }

    #[test]
    fn create_without_files_is_empty() {
        let e = validate(&create_ctx(), None);
        assert_eq!(e, vec![FieldError::new("contents", CONTENTS_EMPTY_MESSAGE)]);
    }

    #[test]
    fn blank_content_and_duplicates() {
        let files = [file("a.txt", Some("  ")), file("b", Some("x")), file("b", Some("y"))];
        let e = validate(&create_ctx(), Some(&files));
        assert_eq!(
            e,
            vec![
                FieldError::new("contents", "must have unique filenames"),
                FieldError::new("contents", CONTENTS_EMPTY_MESSAGE),
            ]
        );
    }

    #[test]
    fn subdirectories_and_malformed_paths() {
        let files = [file("a/b", Some("x")), file(".git", Some("x"))];
        let e = validate(&create_ctx(), Some(&files));
        assert_eq!(
            e,
            vec![
                FieldError::new("contents", SUBDIRECTORY_MESSAGE),
                FieldError::new("Whoops,", "files can't contain malformed path components."),
            ]
        );
    }

    #[test]
    fn description_limit_and_verified_email() {
        let long = "x".repeat(1025);
        let ctx = Context { changed_description: Some(&long), verified_email: false, ..create_ctx() };
        let e = validate(&ctx, Some(&[file("a", Some("b"))]));
        assert_eq!(
            e,
            vec![
                FieldError::new("description", "is too long (maximum is 256 characters)"),
                FieldError::new("user", "must have a verified email"),
            ]
        );
    }

    #[test]
    fn non_string_content() {
        let f = FileInput { name: "a".into(), value: Some(Content::Other { blank: false }), oid: None, delete: false };
        let e = validate(&create_ctx(), Some(&[f]));
        assert_eq!(e, vec![FieldError::new("contents", "must have non-empty string data")]);
    }

    #[test]
    fn update_deleting_every_file_is_refused() {
        let names = vec!["a".to_string()];
        let ctx = Context { creating: false, existing_names: &names, ..create_ctx() };
        let del = FileInput { name: "a".into(), value: None, oid: Some(Oid::new(&"1".repeat(40)).unwrap()), delete: true };
        assert_eq!(validate(&ctx, Some(&[del])), vec![FieldError::new("contents", CONTENTS_EMPTY_MESSAGE)]);
    }

    #[test]
    fn components() {
        assert!(validate_path("ok.txt").is_none());
        assert!(validate_path("GIT~1").is_some());
        assert!(validate_path(".GIT").is_some());
        assert!(validate_path(".git\u{200c}").is_some());
        assert!(validate_path(".gitignore").is_none());
        assert!(validate_path(".git. .").is_some());
    }

    #[test]
    fn data_to_contents_rename_and_delete() {
        let oid = Oid::new(&"2".repeat(40)).unwrap();
        let existing = vec![GistFile { name: "a".into(), oid: oid.clone(), size: 3, data: b"old".to_vec(), truncated: false }];
        let params = [FileParam { key: "a".into(), filename: Some("b".into()), content: None, null: false }];
        let c = data_to_contents(&params, Some(&existing)).unwrap();
        assert_eq!(c[0].name, "b");
        assert_eq!(c[0].value, Some(Content::Text("old".into())));
        assert!(!c[0].delete);
        let params = [FileParam { key: "a".into(), filename: None, content: None, null: true }];
        let c = data_to_contents(&params, Some(&existing)).unwrap();
        assert!(c[0].delete);
        assert_eq!(c[0].oid, Some(oid));
    }
}
