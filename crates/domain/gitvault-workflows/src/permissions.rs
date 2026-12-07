//! `permissions:` of a workflow or job: what the job token may do.

use std::collections::BTreeMap;

use crate::error::WorkflowError;
use crate::yaml::{Node, NodeKind};

/// The scopes a `permissions` mapping may name.
pub const SCOPES: [&str; 15] = [
    "actions",
    "attestations",
    "checks",
    "contents",
    "deployments",
    "discussions",
    "id-token",
    "issues",
    "models",
    "packages",
    "pages",
    "pull-requests",
    "repository-projects",
    "security-events",
    "statuses",
];

/// One scope's level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PermissionLevel {
    /// No access.
    None,
    /// Read access.
    Read,
    /// Read and write access.
    Write,
}

impl PermissionLevel {
    /// The workflow spelling.
    ///
    /// # Returns
    /// `none`, `read` or `write`.
    pub fn as_str(self) -> &'static str {
        match self {
            PermissionLevel::None => "none",
            PermissionLevel::Read => "read",
            PermissionLevel::Write => "write",
        }
    }
}

/// A `permissions:` value as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Permissions {
    /// `read-all`.
    ReadAll,
    /// `write-all`.
    WriteAll,
    /// A mapping; unnamed scopes have no access (`{}` grants nothing).
    Map(BTreeMap<String, PermissionLevel>),
}

impl Permissions {
    /// Reads a `permissions:` node.
    ///
    /// # Parameters:
    /// - `node`: the value.
    ///
    /// # Returns
    /// The permissions.
    ///
    /// # Errors
    /// An unknown scope or level, or `id-token: read` (only `write` and
    /// `none` are valid for `id-token`).
    pub fn from_node(node: &Node) -> Result<Self, WorkflowError> {
        match &node.kind {
            NodeKind::String(s) if s == "read-all" => Ok(Permissions::ReadAll),
            NodeKind::String(s) if s == "write-all" => Ok(Permissions::WriteAll),
            NodeKind::Mapping(m) => {
                let mut out = BTreeMap::new();
                for (k, v) in m {
                    if !SCOPES.contains(&k.as_str()) {
                        return Err(v.error(format!("Unexpected value '{k}'")));
                    }
                    let level = match v.scalar_string().as_deref() {
                        Some("read") => PermissionLevel::Read,
                        Some("write") => PermissionLevel::Write,
                        Some("none") => PermissionLevel::None,
                        _ => return Err(v.error(format!("Unexpected value for permission '{k}'"))),
                    };
                    if k == "id-token" && level == PermissionLevel::Read {
                        return Err(v.error(
                            "Unexpected value 'read' for 'id-token': use 'write' or 'none'",
                        ));
                    }
                    out.insert(k.clone(), level);
                }
                Ok(Permissions::Map(out))
            }
            NodeKind::Null => Ok(Permissions::Map(BTreeMap::new())),
            _ => Err(node.error("Unexpected value for 'permissions'")),
        }
    }

    /// Every scope at the level this value grants.
    ///
    /// # Returns
    /// Scope to level, for every scope in [`SCOPES`].
    pub fn expand(&self) -> BTreeMap<String, PermissionLevel> {
        SCOPES
            .iter()
            .map(|s| {
                let level = match self {
                    // `read-all` cannot grant id-token (it has no read level).
                    Permissions::ReadAll if *s == "id-token" => PermissionLevel::None,
                    Permissions::ReadAll => PermissionLevel::Read,
                    Permissions::WriteAll => PermissionLevel::Write,
                    Permissions::Map(m) => m.get(*s).copied().unwrap_or(PermissionLevel::None),
                };
                (s.to_string(), level)
            })
            .collect()
    }

    /// The permissions a job token gets: the job's `permissions`, else the
    /// workflow's, else the repository default.
    ///
    /// # Parameters:
    /// - `job`: the job's `permissions`, if any.
    /// - `workflow`: the workflow's `permissions`, if any.
    /// - `default_write`: the repository's default is permissive (write)
    ///   rather than restricted (read).
    ///
    /// # Note
    /// The defaults follow GitHub's documented table. Permissive: write on
    /// every scope except `id-token` (none) and `models` (read).
    /// Restricted: read on `contents`, `packages` and `models`, none on the
    /// rest.
    ///
    /// # Returns
    /// Scope to level, for every scope.
    pub fn resolve(
        job: Option<&Permissions>,
        workflow: Option<&Permissions>,
        default_write: bool,
    ) -> BTreeMap<String, PermissionLevel> {
        if let Some(p) = job.or(workflow) {
            return p.expand();
        }
        SCOPES
            .iter()
            .map(|s| {
                let level = match (*s, default_write) {
                    ("id-token", _) => PermissionLevel::None,
                    ("models", _) => PermissionLevel::Read,
                    (_, true) => PermissionLevel::Write,
                    ("contents" | "packages", false) => PermissionLevel::Read,
                    (_, false) => PermissionLevel::None,
                };
                (s.to_string(), level)
            })
            .collect()
    }

    /// Lowers every scope above `max` to `max` (fork pull requests get at
    /// most read access).
    ///
    /// # Parameters:
    /// - `map`: the resolved permissions.
    /// - `max`: the highest level allowed.
    pub fn cap(map: &mut BTreeMap<String, PermissionLevel>, max: PermissionLevel) {
        for level in map.values_mut() {
            if *level > max {
                *level = max;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::Limits;

    fn perms(s: &str) -> Result<Permissions, WorkflowError> {
        let n = Node::parse(s, &Limits::default()).unwrap();
        Permissions::from_node(n.get("permissions").unwrap())
    }

    #[test]
    fn parsing() {
        assert_eq!(
            perms("permissions: read-all").unwrap(),
            Permissions::ReadAll
        );
        assert_eq!(
            perms("permissions: {}").unwrap(),
            Permissions::Map(BTreeMap::new())
        );
        assert!(perms("permissions: {content: read}")
            .unwrap_err()
            .message()
            .contains("Unexpected value 'content'"));
        assert!(perms("permissions: {contents: admin}").is_err());
        assert!(perms("permissions: {id-token: read}").is_err());
        assert!(perms("permissions: {id-token: write}").is_ok());
        assert!(perms("permissions: all").is_err());
    }

    #[test]
    fn resolution_and_cap() {
        let job = perms("permissions: {contents: write}").unwrap();
        let wf = Permissions::WriteAll;
        let r = Permissions::resolve(Some(&job), Some(&wf), true);
        assert_eq!(r["contents"], PermissionLevel::Write);
        assert_eq!(r["issues"], PermissionLevel::None);
        let r = Permissions::resolve(None, Some(&Permissions::ReadAll), true);
        assert_eq!(r["issues"], PermissionLevel::Read);
        assert_eq!(r["id-token"], PermissionLevel::None);
        let mut r = Permissions::resolve(None, None, true);
        assert_eq!(r["contents"], PermissionLevel::Write);
        assert_eq!(r["id-token"], PermissionLevel::None);
        Permissions::cap(&mut r, PermissionLevel::Read);
        assert!(r.values().all(|l| *l <= PermissionLevel::Read));
        let r = Permissions::resolve(None, None, false);
        assert_eq!(r["contents"], PermissionLevel::Read);
        assert_eq!(r["issues"], PermissionLevel::None);
    }
}
