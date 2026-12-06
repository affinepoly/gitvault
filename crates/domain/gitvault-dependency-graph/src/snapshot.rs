//! Dependency submissions (snapshots).
//!
//! The submission body is the `snapshot` schema
//! (`app/api/description/components/schemas/snapshot.yaml`): detector and job
//! metadata, the commit `sha` and `ref`, and manifests keyed by name, each
//! with resolved packages keyed by name. Packages are identified by package
//! URL, have a `relationship` (`direct`/`indirect`) and a `scope`
//! (`runtime`/`development`), and list their direct children as package URLs.
//!
//! [`parse_submission`] is what `Api::RepositoryDependencyGraph` does before
//! forwarding (`app/api/repository_dependency_graph.rb:44-55`): parse the
//! JSON (400 "Problems parsing JSON"), validate it against the schema (422
//! "Invalid request.\n\n..."), then normalize `ref` and `scanned`.

use crate::json::Json;
use crate::purl::PackageUrl;
use crate::schema::{self, SchemaError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Relationship {
    Direct,
    Indirect,
}

impl Relationship {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Indirect => "indirect",
        }
    }
}

/// A dependency's scope. `Unknown` is the review API's value for packages
/// that carry none (`DependencyReview::Dependency::SCOPE_MAPPINGS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Unknown,
    Runtime,
    Development,
}

impl Scope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Runtime => "runtime",
            Self::Development => "development",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub id: String,
    pub correlator: String,
    pub html_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Detector {
    pub name: String,
    pub version: String,
    pub url: String,
}

/// User metadata: up to 8 keys with string, number, boolean or null values.
pub type Metadata = Vec<(String, Json)>;

/// One entry of a manifest's `resolved` map.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedDependency {
    /// The map key (the package name as the detector reported it).
    pub key: String,
    pub package_url: Option<String>,
    pub metadata: Metadata,
    pub relationship: Option<Relationship>,
    pub scope: Option<Scope>,
    /// Package URLs (or names) of direct children.
    pub dependencies: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    /// The map key.
    pub key: String,
    pub name: String,
    /// `file.source_location`: the path relative to the repository root.
    pub source_location: Option<String>,
    pub metadata: Metadata,
    pub resolved: Vec<ResolvedDependency>,
}

impl Manifest {
    /// The path the graph files this manifest under: the source location,
    /// else the name.
    pub fn file_path(&self) -> &str {
        self.source_location.as_deref().unwrap_or(&self.name)
    }
}

/// A validated submission.
#[derive(Clone, Debug, PartialEq)]
pub struct Submission {
    pub version: i64,
    pub job: Job,
    pub sha: String,
    /// Fully qualified, such as `refs/heads/main`.
    pub git_ref: String,
    pub detector: Detector,
    pub metadata: Metadata,
    pub manifests: Vec<Manifest>,
    /// As submitted.
    pub scanned: String,
    /// `scanned` as Unix seconds (legacy `DateTime.parse`).
    pub scanned_at: i64,
}

/// Why a submission body was refused before it reached the snapshot store.
#[derive(Clone, Debug, PartialEq)]
pub enum SubmissionError {
    /// 400 "Problems parsing JSON" (`input_dependency.rb:177`).
    Json,
    /// 422, see [`schema::invalid_request_message`].
    Invalid(Vec<SchemaError>),
}

impl SubmissionError {
    pub fn status(&self) -> u16 {
        match self {
            Self::Json => 400,
            Self::Invalid(_) => 422,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::Json => "Problems parsing JSON".into(),
            Self::Invalid(errors) => schema::invalid_request_message(errors),
        }
    }
}

/// Parse and validate a submission body.
pub fn parse_submission(body: &[u8]) -> Result<Submission, SubmissionError> {
    let blank = body.iter().all(u8::is_ascii_whitespace);
    // `receive` leaves a blank body as nil; the validator then sees null.
    let data = if blank { Json::Null } else { Json::parse(body).map_err(|_| SubmissionError::Json)? };
    let errors = schema::validate(&schema::snapshot_schema(), &data);
    if !errors.is_empty() {
        return Err(SubmissionError::Invalid(errors));
    }
    Ok(from_valid(&data))
}

fn s(j: Option<&Json>) -> String {
    j.and_then(Json::as_str).unwrap_or_default().to_owned()
}

fn opt_s(j: Option<&Json>) -> Option<String> {
    j.and_then(Json::as_str).map(str::to_owned)
}

fn metadata(j: Option<&Json>) -> Metadata {
    j.and_then(Json::as_object).map(<[_]>::to_vec).unwrap_or_default()
}

/// Build the model from a body that passed the schema.
fn from_valid(data: &Json) -> Submission {
    let job = data.get("job");
    let detector = data.get("detector");
    let manifests = data
        .get("manifests")
        .and_then(Json::as_object)
        .unwrap_or_default()
        .iter()
        .map(|(key, m)| Manifest {
            key: key.clone(),
            name: s(m.get("name")),
            source_location: m.get("file").and_then(|f| opt_s(f.get("source_location"))),
            metadata: metadata(m.get("metadata")),
            resolved: m
                .get("resolved")
                .and_then(Json::as_object)
                .unwrap_or_default()
                .iter()
                .map(|(key, d)| ResolvedDependency {
                    key: key.clone(),
                    package_url: opt_s(d.get("package_url")),
                    metadata: metadata(d.get("metadata")),
                    relationship: match d.get("relationship").and_then(Json::as_str) {
                        Some("direct") => Some(Relationship::Direct),
                        Some("indirect") => Some(Relationship::Indirect),
                        _ => None,
                    },
                    scope: match d.get("scope").and_then(Json::as_str) {
                        Some("runtime") => Some(Scope::Runtime),
                        Some("development") => Some(Scope::Development),
                        _ => None,
                    },
                    dependencies: match d.get("dependencies") {
                        Some(Json::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect(),
                        _ => Vec::new(),
                    },
                })
                .collect(),
        })
        .collect();
    let scanned = s(data.get("scanned"));
    Submission {
        version: match data.get("version") {
            Some(Json::Number(n)) => n.as_i64().unwrap_or(i64::MAX),
            _ => 0,
        },
        job: Job {
            id: s(job.and_then(|j| j.get("id"))),
            correlator: s(job.and_then(|j| j.get("correlator"))),
            html_url: job.and_then(|j| opt_s(j.get("html_url"))),
        },
        sha: s(data.get("sha")),
        git_ref: s(data.get("ref")),
        detector: Detector {
            name: s(detector.and_then(|d| d.get("name"))),
            version: s(detector.and_then(|d| d.get("version"))),
            url: s(detector.and_then(|d| d.get("url"))),
        },
        metadata: metadata(data.get("metadata")),
        manifests,
        scanned_at: schema::parse_xmlschema(&scanned).unwrap_or(0),
        scanned,
    }
}

/// A package from a snapshot, resolved to its package URL.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedPackage {
    pub purl: PackageUrl,
    /// The URL as submitted.
    pub raw_purl: String,
    pub relationship: Option<Relationship>,
    pub scope: Scope,
}

impl ResolvedDependency {
    /// The package, when it has a parseable package URL. Snapshot packages
    /// without one are not part of the graph (`DSAPIDependency#initialize`
    /// raises on a malformed URL).
    pub fn package(&self) -> Option<ResolvedPackage> {
        let raw = self.package_url.as_deref()?;
        let purl = PackageUrl::parse(raw).ok()?;
        Some(ResolvedPackage {
            purl,
            raw_purl: raw.to_owned(),
            relationship: self.relationship,
            scope: self.scope.unwrap_or(Scope::Unknown),
        })
    }
}

impl Manifest {
    /// Packages keyed by package URL, first one wins
    /// (`DSAPIManifest#initialize` keys dependencies by `package_url`).
    pub fn packages(&self) -> Vec<ResolvedPackage> {
        let mut out: Vec<ResolvedPackage> = Vec::new();
        for p in self.resolved.iter().filter_map(ResolvedDependency::package) {
            match out.iter_mut().find(|e| e.raw_purl == p.raw_purl) {
                // Legacy assigns into a hash, so the last value wins at the first position.
                Some(e) => *e = p,
                None => out.push(p),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"{
      "version": 0,
      "sha": "ce587453ced02b1526dfb4cb910479d431683101",
      "ref": "refs/heads/main",
      "job": {"correlator": "yourworkflowname_youractionname", "id": "yourrunid"},
      "detector": {"name": "octo-detector", "version": "0.0.1", "url": "https://gitvault.com/octo-org/octo-repo"},
      "scanned": "2022-06-14T20:25:00Z",
      "manifests": {
        "package-lock.json": {
          "name": "package-lock.json",
          "file": {"source_location": "src/package-lock.json"},
          "resolved": {
            "@actions/core": {"package_url": "pkg:/npm/%40actions/core@1.1.9", "dependencies": ["@actions/http-client"]},
            "@actions/http-client": {"package_url": "pkg:/npm/%40actions/http-client@1.0.7", "dependencies": ["tunnel"]},
            "tunnel": {"package_url": "pkg:/npm/tunnel@0.0.6"}
          }
        }
      }
    }"#;

    fn msg(body: &str) -> String {
        parse_submission(body.as_bytes()).unwrap_err().message()
    }

    #[test]
    fn parses_the_documented_example() {
        let s = parse_submission(EXAMPLE.as_bytes()).unwrap();
        assert_eq!(s.git_ref, "refs/heads/main");
        assert_eq!(s.scanned_at, 1_655_238_300);
        let m = &s.manifests[0];
        assert_eq!(m.file_path(), "src/package-lock.json");
        assert_eq!(m.resolved.iter().map(|d| d.key.as_str()).collect::<Vec<_>>(), ["@actions/core", "@actions/http-client", "tunnel"]);
        assert_eq!(m.packages()[0].purl.full_package_name(), "@actions/core");
    }

    #[test]
    fn json_and_root_errors() {
        assert_eq!(parse_submission(b"{").unwrap_err(), SubmissionError::Json);
        assert_eq!(msg(""), "Invalid request.\n\nInvalid input: data cannot be null.");
        assert_eq!(msg("[]"), "Invalid request.\n\nInvalid input: `[]` is not of type `object`.");
        assert_eq!(
            msg("{}"),
            "Invalid request.\n\nInvalid input: object is missing required keys: detector, version, ref, sha, job, scanned."
        );
    }

    #[test]
    fn property_errors_in_legacy_order() {
        let body = r#"{
          "version": 1.0, "sha": "abc", "ref": "heads/main", "scanned": "yesterday",
          "job": {"id": "1", "extra": true},
          "detector": {"name": "d", "version": "1", "url": "u"},
          "metadata": {"a": {}, "b": null},
          "manifests": {"m": {"name": "m", "resolved": {"x": {"package_url": "npm/x", "relationship": "peer", "dependencies": [1]}}}},
          "zzz": 1, "aaa": 2
        }"#;
        assert_eq!(
            msg(body),
            "Invalid request.\n\n\
             Invalid property /version: `1.0` is not of type `integer`.\n\
             Invalid property /job: object is missing required key: correlator.\n\
             Invalid property /job: \"extra\" is not a permitted key.\n\
             Invalid property /sha: At least 40 characters are allowed; 3 were supplied.\n\
             Invalid property /ref: heads/main does not match `/^refs\\//`.\n\
             Invalid property /metadata/a: data type must be one of: string, number, boolean.\n\
             Invalid property /manifests/m/resolved/x/package_url: npm/x does not match `/^pkg/`.\n\
             Invalid property /manifests/m/resolved/x/relationship: `peer` is not a possible value. Must be one of the following: direct, indirect.\n\
             Invalid property /manifests/m/resolved/x/dependencies/0: `1` is not of type `string`.\n\
             Invalid property /scanned: \"yesterday\" is not a valid date-time\n\
             Invalid input: \"aaa\", \"zzz\" are not permitted keys."
        );
    }

    #[test]
    fn length_and_metadata_limits() {
        let long = "a".repeat(65);
        let body = format!(
            r#"{{"version":0,"sha":"{long}","ref":"refs/x","scanned":"2020-06-13T14:52:50-05:00","job":{{"id":"1","correlator":"c"}},"detector":{{"name":"d","version":"1","url":"u"}},"metadata":{{"1":1,"2":2,"3":3,"4":4,"5":5,"6":6,"7":7,"8":8,"9":9}}}}"#
        );
        assert_eq!(
            msg(&body),
            "Invalid request.\n\n\
             Invalid property /sha: Only 64 characters are allowed; 65 were supplied.\n\
             Invalid property /metadata: Object has too many properties. Provided: `9` Max: `8`"
        );
    }
}
