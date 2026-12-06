//! Teams (legacy `packages/orgs/app/models/team.rb`).

use std::collections::{HashMap, HashSet};

use crate::error::TeamValidationError as E;
use crate::ids::{OrgId, TeamId};
use crate::slug::generate_team_slug;

/// `MAX_TEAM_NAME_LENGTH` (team.rb:44). Counted in characters, as Ruby's
/// `length` validator does.
pub const MAX_TEAM_NAME_LENGTH: usize = 255;

/// `enum :privacy, { secret: 0, closed: 1 }` (team.rb:78). Discriminants are
/// the stored values; `closed` is the more visible one
/// (`with_minimum_privacy` compares with `>=`, team.rb:103-105).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TeamPrivacy {
    /// Visible only to org owners and team members.
    Secret = 0,
    /// Visible to every org member.
    Closed = 1,
}

impl TeamPrivacy {
    /// `Team.valid_privacy?` (team.rb:645-647).
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "secret" => Some(Self::Secret),
            "closed" => Some(Self::Closed),
            _ => None,
        }
    }
}

/// A team. Hierarchy is stored as `parent_id`; legacy stores a materialized
/// `tree_path` (lib/arvore/path_string.rb) that this derives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Team {
    pub id: TeamId,
    pub org: OrgId,
    pub name: String,
    pub slug: String,
    pub privacy: TeamPrivacy,
    pub parent: Option<TeamId>,
    /// Soft-deleted, still queued for destruction (team.rb:2550-2562).
    pub deleted: bool,
    /// Team sync / external group mappings (`externally_managed?`).
    pub externally_managed: bool,
    /// `enterprise_team_managed?`.
    pub enterprise_team_managed: bool,
}

impl Team {
    /// A new, closed, top-level team. The slug is empty until `assign_slug`.
    pub fn new(id: TeamId, org: OrgId, name: impl Into<String>) -> Self {
        Self {
            id,
            org,
            name: name.into(),
            slug: String::new(),
            privacy: TeamPrivacy::Closed,
            parent: None,
            deleted: false,
            externally_managed: false,
            enterprise_team_managed: false,
        }
    }

    /// `set_slug` (team.rb:789-792): regenerate when the name changed or the
    /// slug is missing. `others` are the org's other teams; legacy checks every
    /// row in the org except this one, deleted or not (team.rb:814-818).
    pub fn assign_slug(&mut self, name_changed: bool, others: &[Team]) {
        if !name_changed && !self.slug.is_empty() {
            return;
        }
        let id = self.id;
        let org = self.org;
        self.slug = generate_team_slug(&self.name, |c| {
            others
                .iter()
                .any(|t| t.id != id && t.org == org && t.slug == c)
        });
    }

    /// `combined_slug` (team.rb:730-732): `org-login/slug`.
    pub fn combined_slug(&self, org_login: &str) -> String {
        format!("{org_login}/{}", self.slug)
    }
}

/// `Team.find_by_combined_slug` parsing (team.rb:698-707): exactly one `/`,
/// both sides non-blank. `None` where legacy returns nil or raises.
pub fn split_combined_slug(s: &str) -> Option<(&str, &str)> {
    let (org, slug) = s.split_once('/')?;
    if org.trim().is_empty() || slug.trim().is_empty() || slug.contains('/') {
        return None;
    }
    Some((org, slug))
}

/// Ids of `team`'s ancestors, nearest first. Stops at a missing parent, and
/// at a repeat so corrupt data cannot loop.
pub fn ancestor_ids(team: TeamId, teams: &[Team]) -> Vec<TeamId> {
    let by_id: HashMap<TeamId, &Team> = teams.iter().map(|t| (t.id, t)).collect();
    let mut out = Vec::new();
    let mut seen = HashSet::from([team]);
    let mut cur = by_id.get(&team).and_then(|t| t.parent);
    while let Some(p) = cur {
        if !seen.insert(p) {
            break;
        }
        out.push(p);
        cur = by_id.get(&p).and_then(|t| t.parent);
    }
    out
}

/// `ancestor_of?` (team.rb:2904-2906).
pub fn is_ancestor_of(ancestor: TeamId, possible_child: TeamId, teams: &[Team]) -> bool {
    ancestor_ids(possible_child, teams).contains(&ancestor)
}

/// Validates `team` against the org's `teams` (which may include `team`'s
/// stored row; it is ignored). Ports the name and hierarchy validators of
/// team.rb:185-193 in legacy order. Not ported: the teams-per-org limit
/// (team.rb:190, :2115) and `permission` inclusion (team.rb:191).
pub fn validate(team: &Team, teams: &[Team]) -> Result<(), Vec<E>> {
    let mut errs = Vec::new();
    // team.rb:185, :188, :189
    if team.name.trim().is_empty() {
        errs.push(E::NameBlank);
    }
    if team.name.chars().any(|c| c as u32 > 0xFFFF) {
        errs.push(E::NameNotUnicode3);
    }
    if team.name.chars().count() > MAX_TEAM_NAME_LENGTH {
        errs.push(E::NameTooLong);
    }
    // name_and_slug_uniqueness_by_org (team.rb:2562-2571)
    for o in teams
        .iter()
        .filter(|o| o.org == team.org && !o.deleted && o.id != team.id)
    {
        if o.name.to_lowercase() == team.name.to_lowercase() {
            errs.push(E::NameTaken);
        }
        if o.slug == team.slug {
            errs.push(E::SlugTaken);
        }
    }
    // The stored version of `team` is replaced by the candidate, so cycle
    // checks see the new parent.
    let mut view: Vec<Team> = teams.iter().filter(|t| t.id != team.id).cloned().collect();
    view.push(team.clone());
    let parent = team.parent.and_then(|p| view.iter().find(|t| t.id == p));
    if let Some(p) = parent {
        // team.rb:2574-2578
        if p.org != team.org {
            errs.push(E::ParentInOtherOrg);
        }
        // team.rb:2581-2589: the parent's tree_path (root..parent) must not
        // contain this team. Includes parent == self.
        if p.id == team.id || ancestor_ids(p.id, &view).contains(&team.id) {
            errs.push(E::ParentCycle);
        }
        // team.rb:2592-2596
        if p.privacy == TeamPrivacy::Secret {
            errs.push(E::ParentSecret);
        }
        // team.rb:2598-2608
        if p.externally_managed {
            errs.push(E::ParentExternallyManaged);
        }
        if p.enterprise_team_managed {
            errs.push(E::ParentEnterpriseManaged);
        }
    }
    // validate_secret_or_nested (team.rb:2611-2616)
    if team.privacy == TeamPrivacy::Secret {
        if parent.is_some() {
            errs.push(E::SecretChild);
        }
        if teams
            .iter()
            .any(|c| c.parent == Some(team.id) && c.id != team.id)
        {
            errs.push(E::SecretParent);
        }
    }
    if errs.is_empty() {
        Ok(())
    } else {
        Err(errs)
    }
}

/// `ELIGIBLITY_STATUSES` (team.rb:59-67): can `candidate` become a child of
/// `parent`?
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChildEligibility {
    Secret,
    Ancestor,
    Child,
    Eligible,
    Permission,
}

/// `determine_child_team_eligibility` (team.rb:2888-2899). `viewer_can_admin`
/// is the result of `candidate.adminable_by?(viewer)`, which needs the
/// authorization service.
pub fn child_eligibility(
    candidate: &Team,
    parent: &Team,
    teams: &[Team],
    viewer_can_admin: bool,
) -> ChildEligibility {
    if candidate.privacy == TeamPrivacy::Secret {
        ChildEligibility::Secret
    } else if is_ancestor_of(candidate.id, parent.id, teams) {
        ChildEligibility::Ancestor
    } else if candidate.parent == Some(parent.id) {
        ChildEligibility::Child
    } else if viewer_can_admin {
        ChildEligibility::Eligible
    } else {
        ChildEligibility::Permission
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const O: OrgId = OrgId(1);

    fn t(id: u64, name: &str, parent: Option<u64>) -> Team {
        let mut t = Team::new(TeamId(id), O, name);
        t.slug = crate::slug::parameterize(name);
        t.parent = parent.map(TeamId);
        t
    }

    #[test]
    fn privacy_parse_and_order() {
        assert_eq!(TeamPrivacy::parse("secret"), Some(TeamPrivacy::Secret));
        assert_eq!(TeamPrivacy::parse("visible"), None);
        assert!(TeamPrivacy::Closed > TeamPrivacy::Secret);
    }

    #[test]
    fn slug_assignment_skips_own_row_and_suffixes() {
        let others = vec![t(1, "ruby team", None)];
        let mut n = Team::new(TeamId(2), O, "Ruby-Team");
        n.assign_slug(true, &others);
        assert_eq!(n.slug, "ruby-team-1");
        let mut same = others[0].clone();
        same.assign_slug(true, &others);
        assert_eq!(same.slug, "ruby-team");
        // name unchanged and slug present: kept
        let mut k = t(3, "x", None);
        k.slug = "custom".into();
        k.assign_slug(false, &others);
        assert_eq!(k.slug, "custom");
    }

    #[test]
    fn name_rules() {
        let mut n = t(1, " ", None);
        n.slug = "team".into();
        assert_eq!(validate(&n, &[]), Err(vec![E::NameBlank]));
        let n = t(1, &"a".repeat(256), None);
        assert_eq!(validate(&n, &[]), Err(vec![E::NameTooLong]));
        let n = t(1, "a😀", None);
        assert_eq!(validate(&n, &[]), Err(vec![E::NameNotUnicode3]));
    }

    #[test]
    fn uniqueness_name_ci_slug_cs_ignores_deleted() {
        let existing = vec![t(1, "Web", None)];
        let mut n = t(2, "WEB", None);
        n.slug = "Web-x".into();
        assert_eq!(validate(&n, &existing), Err(vec![E::NameTaken]));
        let mut gone = existing.clone();
        gone[0].deleted = true;
        assert!(validate(&t(2, "web", None), &gone).is_ok());
    }

    #[test]
    fn cycles_rejected() {
        let teams = vec![t(1, "a", None), t(2, "b", Some(1)), t(3, "c", Some(2))];
        let mut a = teams[0].clone();
        a.parent = Some(TeamId(3));
        assert_eq!(validate(&a, &teams), Err(vec![E::ParentCycle]));
        a.parent = Some(TeamId(1));
        assert_eq!(validate(&a, &teams), Err(vec![E::ParentCycle]));
        let mut c = teams[2].clone();
        c.parent = Some(TeamId(1));
        assert!(validate(&c, &teams).is_ok());
        assert_eq!(ancestor_ids(TeamId(3), &teams), vec![TeamId(2), TeamId(1)]);
    }

    #[test]
    fn parent_rules() {
        let mut p = t(1, "p", None);
        p.privacy = TeamPrivacy::Secret;
        p.externally_managed = true;
        let mut other = t(5, "o", None);
        other.org = OrgId(9);
        let teams = vec![p, other];
        let c = t(2, "c", Some(1));
        assert_eq!(
            validate(&c, &teams),
            Err(vec![E::ParentSecret, E::ParentExternallyManaged])
        );
        let c = t(2, "c", Some(5));
        assert_eq!(validate(&c, &teams), Err(vec![E::ParentInOtherOrg]));
    }

    #[test]
    fn secret_cannot_be_nested() {
        let teams = vec![t(1, "p", None), t(2, "c", Some(1))];
        let mut p = teams[0].clone();
        p.privacy = TeamPrivacy::Secret;
        assert_eq!(validate(&p, &teams), Err(vec![E::SecretParent]));
        let mut c = teams[1].clone();
        c.privacy = TeamPrivacy::Secret;
        assert_eq!(validate(&c, &teams), Err(vec![E::SecretChild]));
    }

    #[test]
    fn eligibility_order() {
        let teams = vec![t(1, "a", None), t(2, "b", Some(1)), t(3, "c", None)];
        let e = |c: usize, p: usize, adm| child_eligibility(&teams[c], &teams[p], &teams, adm);
        assert_eq!(e(0, 1, true), ChildEligibility::Ancestor);
        assert_eq!(e(1, 0, true), ChildEligibility::Child);
        assert_eq!(e(2, 0, true), ChildEligibility::Eligible);
        assert_eq!(e(2, 0, false), ChildEligibility::Permission);
    }

    #[test]
    fn combined_slug_parsing() {
        assert_eq!(split_combined_slug("org/web"), Some(("org", "web")));
        assert_eq!(split_combined_slug("org/web/x"), None);
        assert_eq!(split_combined_slug("/web"), None);
        assert_eq!(split_combined_slug("orgweb"), None);
    }
}
