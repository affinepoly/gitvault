//! Response bodies in legacy key order (`app/api/serializer/gists_dependency.rb`).

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use serde::ser::{Serialize, SerializeMap, SerializeSeq, Serializer};
use serde_json::Value;

use gitvault_api::encode::legacy_encode;
use gitvault_api::shared::node_id::{msgpack_str, msgpack_uint, node_id};
use gitvault_api::shared::time::xmlschema;
use gitvault_gists::files::{limit_files, mime_and_language, MAX_FILES};
use gitvault_gists::model::{Gist, GistComment, GistFile, GistUser, HistoryEntry};

use crate::GistsConfig;

/// A JSON value whose objects keep insertion order and may have dynamic keys.
pub enum J {
    V(Value),
    O(Vec<(String, J)>),
    A(Vec<J>),
}

impl J {
    pub fn obj() -> Self {
        J::O(Vec::new())
    }
    pub fn set(&mut self, k: impl Into<String>, v: impl Into<J>) -> &mut Self {
        if let J::O(entries) = self {
            entries.push((k.into(), v.into()));
        }
        self
    }
}

impl From<Value> for J {
    fn from(v: Value) -> Self {
        J::V(v)
    }
}
impl From<&str> for J {
    fn from(v: &str) -> Self {
        J::V(v.into())
    }
}
impl From<String> for J {
    fn from(v: String) -> Self {
        J::V(v.into())
    }
}
impl From<bool> for J {
    fn from(v: bool) -> Self {
        J::V(v.into())
    }
}
impl From<u64> for J {
    fn from(v: u64) -> Self {
        J::V(v.into())
    }
}
impl From<Option<String>> for J {
    fn from(v: Option<String>) -> Self {
        J::V(v.map_or(Value::Null, Value::from))
    }
}

impl Serialize for J {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            J::V(v) => v.serialize(s),
            J::A(items) => {
                let mut seq = s.serialize_seq(Some(items.len()))?;
                for i in items {
                    seq.serialize_element(i)?;
                }
                seq.end()
            }
            J::O(entries) => {
                let mut m = s.serialize_map(Some(entries.len()))?;
                for (k, v) in entries {
                    m.serialize_entry(k, v)?;
                }
                m.end()
            }
        }
    }
}

/// `simple_user_hash` (`app/api/serializer/user_dependency.rb:17-52`): the
/// same fields as `gitvault-api`'s repository bodies, whose serializer is
/// private to that module.
pub fn user_json(cfg: &GistsConfig, u: &GistUser) -> J {
    let base = format!("{}{}", cfg.api_base, legacy_encode(&format!("/users/{}", u.login)));
    let mut h = J::obj();
    h.set("login", u.login.clone())
        .set("id", u.id)
        .set("node_id", node_id("U", u.id))
        .set("avatar_url", format!("{}/u/{}?v=4", cfg.avatars_base, u.id))
        .set("gravatar_id", "")
        .set("url", base.clone())
        .set("html_url", format!("{}/{}", cfg.web_base, u.login))
        .set("followers_url", format!("{base}/followers"))
        .set("following_url", format!("{base}/following{{/other_user}}"))
        .set("gists_url", format!("{base}/gists{{/gist_id}}"))
        .set("starred_url", format!("{base}/starred{{/owner}}{{/repo}}"))
        .set("subscriptions_url", format!("{base}/subscriptions"))
        .set("organizations_url", format!("{base}/orgs"))
        .set("repos_url", format!("{base}/repos"))
        .set("events_url", format!("{base}/events{{/privacy}}"))
        .set("received_events_url", format!("{base}/received_events"))
        .set("type", "User")
        .set("user_view_type", "public")
        .set("site_admin", false);
    h
}

fn finish(prefix: &str, buf: &[u8]) -> String {
    format!("{prefix}_{}", URL_SAFE_NO_PAD.encode(buf))
}

/// Global id `G`, template `[0, user_id, repo_name]`
/// (`config/global_id_metadata.yaml:401`).
pub fn gist_node_id(gist: &Gist) -> String {
    let mut buf = vec![0x93, 0x00];
    match gist.owner_id {
        Some(u) => msgpack_uint(&mut buf, u),
        None => buf.push(0xc0),
    }
    msgpack_str(&mut buf, gist.repo_name.as_bytes());
    finish("G", &buf)
}

/// Global id `GC`, template `[0, user_id, gist_id, id]`
/// (`config/global_id_metadata.yaml:411`).
pub fn comment_node_id(c: &GistComment) -> String {
    let mut buf = vec![0x94, 0x00];
    msgpack_uint(&mut buf, c.user_id);
    msgpack_uint(&mut buf, c.gist_id);
    msgpack_uint(&mut buf, c.id);
    finish("GC", &buf)
}

/// What one `gist_hash` call shows.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shape {
    pub files: bool,
    pub full: bool,
}

/// The data a `gist_hash` needs, loaded by the handler.
pub struct GistData<'a> {
    pub gist: &'a Gist,
    pub owner: Option<GistUser>,
    pub comments: u64,
    /// `options[:version]` when it is not the default branch.
    pub version: Option<String>,
    pub files: Vec<GistFile>,
    /// Full only.
    pub fork_of: Option<J>,
    pub forks: Vec<J>,
    pub history: Vec<J>,
}

/// `gist_hash` (`gists_dependency.rb:15`).
pub fn gist_json(cfg: &GistsConfig, d: GistData<'_>, shape: Shape) -> J {
    let g = d.gist;
    let id = &g.repo_name;
    let user_param = d.owner.as_ref().map_or("anonymous".to_string(), |u| u.login.clone());
    let mut files = J::obj();
    if shape.full || shape.files {
        for f in limit_files(&d.files, MAX_FILES) {
            let binary = f.is_binary();
            let (mime, language) = mime_and_language(&f.name, binary);
            let mut e = J::obj();
            e.set("filename", f.name.clone())
                .set("type", mime)
                .set("language", language.map(str::to_string))
                .set(
                    "raw_url",
                    format!(
                        "{}/{}/{}/raw/{}/{}",
                        cfg.gist_raw_base,
                        legacy_encode(&user_param),
                        id,
                        f.oid.as_str(),
                        legacy_encode(&f.name)
                    ),
                )
                .set("size", f.size);
            if shape.full {
                e.set("truncated", f.truncated);
                if binary {
                    e.set("content", STANDARD.encode(&f.data)).set("encoding", "base64");
                } else {
                    e.set("content", String::from_utf8_lossy(&f.data).into_owned()).set("encoding", "utf-8");
                }
            }
            files.set(f.name.clone(), e);
        }
    }
    let url = match &d.version {
        Some(v) => format!("{}/gists/{id}/{v}", cfg.api_base),
        None => format!("{}/gists/{id}", cfg.api_base),
    };
    let mut h = J::obj();
    h.set("url", url)
        .set("forks_url", format!("{}/gists/{id}/forks", cfg.api_base))
        .set("commits_url", format!("{}/gists/{id}/commits", cfg.api_base))
        .set("id", id.clone())
        .set("node_id", gist_node_id(g))
        .set("git_pull_url", format!("{}/{id}.git", cfg.gist_base))
        .set("git_push_url", format!("{}/{id}.git", cfg.gist_base))
        .set("html_url", format!("{}/{id}", cfg.gist_base))
        .set("files", files)
        .set("public", g.public)
        .set("created_at", xmlschema(g.created_at))
        .set("updated_at", xmlschema(g.updated_at))
        .set("description", g.description.clone())
        .set("comments", d.comments)
        .set("user", Value::Null)
        .set("comments_enabled", g.comments_enabled)
        .set("comments_url", format!("{}/gists/{id}/comments", cfg.api_base));
    if let Some(o) = &d.owner {
        h.set("owner", user_json(cfg, o));
    }
    if shape.full {
        if let Some(p) = d.fork_of {
            h.set("fork_of", p);
        }
        h.set("forks", J::A(d.forks));
        h.set("history", J::A(d.history));
    }
    if shape.full || shape.files {
        h.set("truncated", d.files.len() > MAX_FILES);
    }
    h
}

/// One `gist_forks` entry.
pub fn fork_json(cfg: &GistsConfig, f: &Gist, owner: Option<&GistUser>) -> J {
    let mut h = J::obj();
    h.set("url", format!("{}/gists/{}", cfg.api_base, f.repo_name))
        .set("user", owner.map_or(J::V(Value::Null), |u| user_json(cfg, u)))
        .set("id", f.repo_name.clone())
        .set("created_at", xmlschema(f.created_at))
        .set("updated_at", xmlschema(f.updated_at));
    h
}

/// One `gist_history` entry.
pub fn history_json(cfg: &GistsConfig, gist: &Gist, e: &HistoryEntry, user: Option<&GistUser>) -> J {
    let mut status = J::obj();
    if let Some(s) = e.stats {
        status.set("total", s.total()).set("additions", s.additions).set("deletions", s.deletions);
    }
    let mut h = J::obj();
    h.set("user", user.map_or(J::V(Value::Null), |u| user_json(cfg, u)))
        .set("version", e.oid.as_str())
        .set("committed_at", xmlschema(e.authored_at))
        .set("change_status", status)
        .set("url", format!("{}/gists/{}/{}", cfg.api_base, gist.repo_name, e.oid.as_str()));
    h
}

/// `gist_comment_hash` (`gists_dependency.rb`), with the default `body`
/// media type part (`mime_body_hash`).
pub fn comment_json(cfg: &GistsConfig, gist: &Gist, c: &GistComment, user: Option<&GistUser>) -> J {
    // `author_association`: the gist owner is OWNER, anyone else NONE.
    let association = if gist.owner_id == Some(c.user_id) { "OWNER" } else { "NONE" };
    let mut h = J::obj();
    h.set("url", format!("{}/gists/{}/comments/{}", cfg.api_base, gist.repo_name, c.id))
        .set("id", c.id)
        .set("node_id", comment_node_id(c))
        .set("user", user.map_or(J::V(Value::Null), |u| user_json(cfg, u)))
        .set("author_association", association)
        .set("created_at", xmlschema(c.created_at))
        .set("updated_at", xmlschema(c.updated_at))
        .set("body", c.body.clone());
    h
}
