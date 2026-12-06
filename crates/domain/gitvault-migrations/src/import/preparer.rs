//! `ImportPreparer#call` (`lib/github/migrator/import_preparer.rb`):
//! unpack an archive, check its schema version and create one migratable
//! resource (state `import`) per serialized model, translating URLs for
//! 1.2.0 archives. Conflict detection is [`crate::import::conflicts`].

use serde_json::Value;

use crate::error::MigrationError;
use crate::import::resource::{MigratableResource, ResourceSet, ResourceState, MIGRATABLE_MODELS};
use crate::import::{UrlTemplates, UrlTranslator};
use crate::schema;
use crate::tar::{read_tar_gz, Entry};

/// The prepared import.
#[derive(Clone, Debug, PartialEq)]
pub struct PreparedImport {
    pub schema_version: String,
    pub resources: ResourceSet,
    /// The archive's `urls.json`, when present (`archive_url_templates`).
    pub url_templates: Option<UrlTemplates>,
    pub entries: Vec<Entry>,
}

/// Prepares `archive` under `guid`. `guid_in_use` is
/// `MigratableResource.where(guid:).any?` (`verify_new_guid!`).
pub fn prepare(
    guid: &str,
    archive: &[u8],
    guid_in_use: bool,
    scheme: &str,
    host: &str,
) -> Result<PreparedImport, MigrationError> {
    if guid_in_use {
        return Err(MigrationError::GuidCollision(guid.into()));
    }
    let entries = read_tar_gz(archive)?;
    let file = |name: &str| entries.iter().find(|e| e.path == name);

    let schema_file = file("schema.json").ok_or(MigrationError::UnsupportedArchive)?;
    let version = serde_json::from_slice::<Value>(&schema_file.data)
        .ok()
        .and_then(|v| v.get("version").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default();
    if !schema::can_import(&version) {
        return Err(MigrationError::UnsupportedSchemaVersion(version));
    }

    let url_templates = file("urls.json")
        .and_then(|f| serde_json::from_slice::<Value>(&f.data).ok())
        .and_then(|v| UrlTemplates::from_json(&v));
    let translate = schema::can_translate_urls(&version);
    let translator = UrlTranslator::new(url_templates.clone(), scheme, host);

    let mut resources = ResourceSet::default();
    for mm in MIGRATABLE_MODELS.iter().filter(|m| m.importable) {
        let prefix = format!("{}_", mm.plural);
        let mut files: Vec<&Entry> = entries
            .iter()
            .filter(|e| !e.path.contains('/') && e.path.starts_with(&prefix) && e.path.ends_with(".json"))
            .collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        for f in files {
            let models: Vec<Value> = serde_json::from_slice(&f.data).map_err(|_| MigrationError::InvalidArchive)?;
            for m in models {
                let model_type = m.get("type").and_then(Value::as_str).unwrap_or(mm.model_type);
                let Some(url) = m.get("url").and_then(Value::as_str) else { continue };
                // INSERT IGNORE: one resource per source URL.
                if resources.by_source_url(url).is_some() {
                    continue;
                }
                let target_url = if translate { translator.translate(mm.model_type, url)? } else { None };
                resources.resources.push(MigratableResource {
                    guid: guid.into(),
                    model_type: Some(model_type.into()),
                    source_url: url.into(),
                    target_url,
                    state: ResourceState::Import,
                    model_id: None,
                    warning: None,
                });
            }
        }
    }
    Ok(PreparedImport { schema_version: version, resources, url_templates, entries })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tar::write_tar_gz;

    fn archive(version: &str, extra: Vec<Entry>) -> Vec<u8> {
        let mut e = vec![Entry::new("schema.json", format!("{{\"version\":\"{version}\",\"gitvault_sha\":\"x\"}}").into_bytes())];
        e.extend(extra);
        write_tar_gz(&e).unwrap()
    }

    #[test]
    fn creates_resources_in_model_order() {
        let a = archive(
            "1.0.1",
            vec![
                Entry::new("issues_000001.json", br#"[{"type":"issue","url":"https://s/a/b/issues/1"}]"#.to_vec()),
                Entry::new("users_000002.json", br#"[{"type":"user","url":"https://s/b"}]"#.to_vec()),
                Entry::new("users_000001.json", br#"[{"type":"user","url":"https://s/a"},{"type":"user","url":"https://s/a"}]"#.to_vec()),
                Entry::new("bots_000001.json", br#"[{"type":"user","url":"https://s/x[bot]"}]"#.to_vec()),
            ],
        );
        let p = prepare("g", &a, false, "https", "gv.test").unwrap();
        let urls: Vec<_> = p.resources.resources.iter().map(|r| r.source_url.as_str()).collect();
        assert_eq!(urls, ["https://s/a", "https://s/b", "https://s/a/b/issues/1"]);
        assert!(p.resources.resources.iter().all(|r| r.state == ResourceState::Import && r.target_url.is_none()));
    }

    #[test]
    fn translates_for_url_translation_schema() {
        let a = archive("1.2.0", vec![Entry::new("users_000001.json", br#"[{"type":"user","url":"https://s/mona"}]"#.to_vec())]);
        let p = prepare("g", &a, false, "https", "gv.test").unwrap();
        assert_eq!(p.resources.resources[0].target_url.as_deref(), Some("https://gv.test/mona"));
    }

    #[test]
    fn errors() {
        assert_eq!(
            prepare("g", &archive("1.0.1", vec![]), true, "https", "h").unwrap_err().message(),
            "g is already in use and cannot be used for a new import."
        );
        let no_schema = write_tar_gz(&[Entry::new("users_000001.json", b"[]".to_vec())]).unwrap();
        assert_eq!(prepare("g", &no_schema, false, "https", "h"), Err(MigrationError::UnsupportedArchive));
        assert!(matches!(prepare("g", &archive("9.9.9", vec![]), false, "https", "h"), Err(MigrationError::UnsupportedSchemaVersion(_))));
    }
}
