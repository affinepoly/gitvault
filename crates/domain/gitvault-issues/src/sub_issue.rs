//! Sub-issue rules (legacy packages/hierarchy/app/models/sub_issue.rb).
//!
//! Pure checks over a parent map; the store supplies the current edges.

use std::collections::HashMap;

use crate::error::IssueError;
use crate::ids::IssueId;

/// `MAXIMUM_HEIGHT = 7` (sub_issue.rb:11).
pub const MAXIMUM_HEIGHT: usize = 7;
/// `MAXIMUM_BREADTH = 100` (sub_issue.rb:12).
pub const MAXIMUM_BREADTH: usize = 100;
/// sub_issue.rb:13.
pub const MAXIMUM_HEIGHT_MESSAGE: &str =
    "You can’t add more than 7 layers of sub-issues. To add a sub-issue, remove a parent issue at any level.";

/// The parent/child edges of a repository network (child to parent; each
/// child has at most one parent).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubIssueGraph {
    parent_of: HashMap<IssueId, IssueId>,
}

impl SubIssueGraph {
    pub fn from_edges(edges: impl IntoIterator<Item = (IssueId, IssueId)>) -> Self {
        Self { parent_of: edges.into_iter().map(|(parent, child)| (child, parent)).collect() }
    }

    pub fn parent(&self, child: IssueId) -> Option<IssueId> {
        self.parent_of.get(&child).copied()
    }

    pub fn children(&self, parent: IssueId) -> Vec<IssueId> {
        let mut v: Vec<IssueId> = self.parent_of.iter().filter(|(_, p)| **p == parent).map(|(c, _)| *c).collect();
        v.sort();
        v
    }

    /// Height of the subtree under `issue` (0 for a leaf), as `SubIssueList#height`.
    pub fn height(&self, issue: IssueId) -> usize {
        self.children(issue).into_iter().map(|c| self.height(c) + 1).max().unwrap_or(0)
    }

    /// Validates adding `child` under `parent`. `child_is_pr`/`parent_is_pr`
    /// come from the issue rows. Checks, in legacy order: issues only (:136-142),
    /// breadth (:145-160), self (:255-259), duplicate (:287-291), one parent
    /// (:262-266), cycle (:269-284), height (:320-370).
    pub fn check_add(&self, parent: IssueId, child: IssueId, parent_is_pr: bool, child_is_pr: bool) -> Result<(), IssueError> {
        let mut errs = Vec::new();
        let mut add = |f: &'static str, m: &str| errs.push(crate::error::ValidationError::new(f, m));
        if child_is_pr {
            add("sub_issue", "may only be an issue");
        }
        if parent_is_pr {
            add("parent", "may only be an issue");
        }
        if self.children(parent).len() >= MAXIMUM_BREADTH {
            add("parent", &format!("cannot have more than {MAXIMUM_BREADTH} sub-issues"));
        }
        if parent == child {
            add("sub_issue", "cannot be the same as the parent issue");
        }
        if self.parent(child) == Some(parent) {
            add("issue", "may not contain duplicate sub-issues");
        }
        if self.parent(child).is_some() {
            add("sub_issue", "may only have one parent");
        }
        if parent != child && self.is_ancestor(child, parent) {
            add("sub_issue", "may not create a circular dependency");
        }
        if !errs.is_empty() {
            return Err(IssueError::Invalid(errs));
        }
        // Height: the new subtree height propagates up the ancestor chain
        // (update_heights_up_hierarchy_on_create, :351-397).
        let mut height = self.height(child) + 1;
        let mut node = parent;
        loop {
            if height <= self.height(node) {
                return Ok(());
            }
            if height > MAXIMUM_HEIGHT {
                return Err(IssueError::invalid("sub_issue", MAXIMUM_HEIGHT_MESSAGE));
            }
            match self.parent(node) {
                Some(p) => {
                    node = p;
                    height += 1;
                }
                None => return Ok(()),
            }
        }
    }

    /// Whether `a` is `b` or an ancestor of `b`.
    fn is_ancestor(&self, a: IssueId, b: IssueId) -> bool {
        let mut cur = Some(b);
        let mut guard = 0;
        while let Some(n) = cur {
            if n == a {
                return true;
            }
            guard += 1;
            if guard > 10_000 {
                return false;
            }
            cur = self.parent(n);
        }
        false
    }

    pub fn add(&mut self, parent: IssueId, child: IssueId) {
        self.parent_of.insert(child, parent);
    }

    pub fn remove(&mut self, parent: IssueId, child: IssueId) -> bool {
        if self.parent(child) == Some(parent) {
            self.parent_of.remove(&child);
            true
        } else {
            false
        }
    }
}
