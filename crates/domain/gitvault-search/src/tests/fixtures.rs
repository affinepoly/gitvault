//! A small world for query and visibility tests.

use std::collections::BTreeMap;

use crate::documents::*;
use crate::fields::Directory;
use crate::visibility::{RepoAccess, RepoRef, Viewer};

pub struct Repo {
    pub id: i64,
    pub owner: &'static str,
    pub owner_id: i64,
    pub name: &'static str,
    pub public: bool,
}

pub struct World {
    pub users: BTreeMap<&'static str, i64>,
    pub repos: Vec<Repo>,
    /// (user id, repo id) read grants on private repositories.
    pub grants: Vec<(i64, i64)>,
    /// (viewer id, repo id) blocked by conditional access.
    pub protected: Vec<(i64, i64)>,
}

pub const MONA: i64 = 1;
pub const HUBOT: i64 = 2;
pub const OCTO_ORG: i64 = 10;
pub const EVIL: i64 = 3;

impl World {
    pub fn new() -> Self {
        let users = BTreeMap::from([("mona", MONA), ("hubot", HUBOT), ("octo", OCTO_ORG), ("evil", EVIL)]);
        let repos = vec![
            Repo { id: 100, owner: "octo", owner_id: OCTO_ORG, name: "public-app", public: true },
            Repo { id: 101, owner: "octo", owner_id: OCTO_ORG, name: "secret", public: false },
            Repo { id: 102, owner: "mona", owner_id: MONA, name: "dotfiles", public: true },
            Repo { id: 103, owner: "mona", owner_id: MONA, name: "diary", public: false },
            Repo { id: 104, owner: "evil", owner_id: EVIL, name: "hidden", public: false },
        ];
        // mona reads octo/secret and her own diary.
        let grants = vec![(MONA, 101), (MONA, 103)];
        Self { users, repos, grants, protected: vec![] }
    }

    pub fn mona(&self) -> Viewer {
        Viewer { user_id: MONA, login: "mona".into(), can_search_private: true, bot: false }
    }

    pub fn mona_public_token(&self) -> Viewer {
        Viewer { can_search_private: false, ..self.mona() }
    }

    pub fn hubot(&self) -> Viewer {
        Viewer { user_id: HUBOT, login: "hubot".into(), can_search_private: true, bot: false }
    }

    fn readable(&self, v: &Viewer, id: i64) -> bool {
        self.grants.contains(&(v.user_id, id))
    }
}

impl Directory for World {
    fn user_id(&self, login: &str) -> Option<i64> {
        self.users.get(login).copied()
    }

    fn language_id(&self, alias: &str) -> Option<i64> {
        match alias {
            "rust" => Some(327),
            "ruby" => Some(326),
            "c-sharp" => Some(42),
            _ => None,
        }
    }
}

impl RepoAccess for World {
    fn repo_by_nwo(&self, nwo: &str) -> Option<RepoRef> {
        let (o, n) = nwo.split_once('/')?;
        self.repos
            .iter()
            .find(|r| r.owner.eq_ignore_ascii_case(o) && r.name.eq_ignore_ascii_case(n))
            .map(|r| RepoRef { id: r.id, public: r.public, owner_id: r.owner_id })
    }

    fn searchable_owner_ids(&self, logins: &[String], _viewer: Option<&Viewer>) -> Vec<i64> {
        logins.iter().filter_map(|l| self.users.get(l.to_lowercase().as_str()).copied()).collect()
    }

    fn public_repo_ids_owned_by(&self, owner_ids: &[i64]) -> Vec<i64> {
        self.repos.iter().filter(|r| r.public && owner_ids.contains(&r.owner_id)).map(|r| r.id).collect()
    }

    fn readable_private_repo_ids_owned_by(&self, viewer: &Viewer, owner_ids: &[i64]) -> Vec<i64> {
        self.repos
            .iter()
            .filter(|r| !r.public && owner_ids.contains(&r.owner_id) && self.readable(viewer, r.id))
            .map(|r| r.id)
            .collect()
    }

    fn readable_repo_ids(&self, viewer: &Viewer, repo_ids: &[i64]) -> Vec<i64> {
        repo_ids.iter().copied().filter(|id| self.readable(viewer, *id)).collect()
    }

    fn associated_repo_ids(&self, viewer: &Viewer, exclude_public: bool) -> Vec<i64> {
        self.repos
            .iter()
            .filter(|r| self.readable(viewer, r.id) && !(exclude_public && r.public))
            .map(|r| r.id)
            .collect()
    }

    fn protected_repo_ids(&self, viewer: &Viewer) -> Vec<i64> {
        self.protected.iter().filter(|(v, _)| *v == viewer.user_id).map(|(_, r)| *r).collect()
    }
}

pub fn repo_facts(world: &World, repo_id: i64) -> RepoFacts {
    let r = world.repos.iter().find(|r| r.id == repo_id).expect("repo");
    RepoFacts {
        id: r.id,
        network_id: r.id,
        public: r.public,
        has_issues: true,
        language: Some(Language { name: "Rust".into(), linguist_id: 327 }),
        ..RepoFacts::default()
    }
}

pub fn issue(world: &World, id: i64, repo_id: i64, title: &str) -> IssueInput {
    IssueInput {
        id,
        title: title.into(),
        body: format!("body of {title}"),
        author_id: MONA,
        repo: repo_facts(world, repo_id),
        state: "open".into(),
        number: id,
        created_at: format!("2020-01-{:02}T10:00:00Z", (id % 28) + 1),
        updated_at: "2020-02-01T10:00:00Z".into(),
        ..IssueInput::default()
    }
}

pub fn repository(world: &World, id: i64) -> RepositoryInput {
    let r = world.repos.iter().find(|r| r.id == id).expect("repo");
    RepositoryInput {
        id,
        name: r.name.into(),
        name_with_owner: format!("{}/{}", r.owner, r.name),
        description: Some(format!("the {} repository", r.name)),
        network_id: id,
        owner_id: r.owner_id,
        created_at: "2019-05-01T00:00:00Z".into(),
        updated_at: "2020-05-01T00:00:00Z".into(),
        public: r.public,
        visibility: if r.public { "public".into() } else { "private".into() },
        stargazer_count: id - 99,
        searchable: true,
        ..RepositoryInput::default()
    }
}
