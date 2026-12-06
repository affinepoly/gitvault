//! Deletion and restore rules.
//!
//! Every function is pure: it takes the package, all its versions and a
//! [`Ctx`], and returns a [`Change`] (the rows to write and the events to
//! put in the outbox in the same transaction, fundamental 08) or the legacy
//! error. Access checks are not done here; the API layer runs them in the
//! legacy order around the precondition helpers.
//!
//! Sources: `Registry::Package#delete!` / `#restore!`
//! (registry/package.rb:465-596), `Registry::PackageVersion#delete!` /
//! `#restore!` (package_version.rb:350-485) and the v2 paths of
//! `app/api/packages.rb` (`delete_v2_package`, `restore_v2_package`,
//! `delete_v2_package_version`, `restore_v2_package_version`).

use crate::ecosystem::PackageType;
use crate::error::{MigrationOp, PackageError, PUBLIC_VERSION_DELETE_LIMIT};
use crate::name;
use crate::package::{without_base_layer, AccessModel, Package, PackageVersion};
use crate::{PackageId, UnixTime, UserId, VersionId};

/// Deleted packages can be restored for 30 days
/// (`within_30_days`, registry/package.rb:534-535).
pub const RESTORE_WINDOW_DAYS: i64 = 30;

/// Whether a record deleted at `deleted_at` is still restorable at `now`
/// (`Time.now.utc.ago(30.days) <= deleted_at`).
pub fn within_restore_window(deleted_at: UnixTime, now: UnixTime) -> bool {
    now.0 - RESTORE_WINDOW_DAYS * UnixTime::DAY <= deleted_at.0
}

/// Request context.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ctx {
    pub actor: Option<UserId>,
    pub now: UnixTime,
    /// The package is publicly visible: the repository is public for a
    /// repository-backed package, the visibility is public for a granular
    /// one. Gates the download-count threshold.
    pub public: bool,
    /// A fresh random token for `deleted_<token>` names (legacy
    /// `SecureRandom.uuid`).
    pub token: String,
}

/// Audit and billing events (legacy `GlobalInstrumenter` events of the same
/// names).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackageEvent {
    /// `package_registry.package_deleted`.
    PackageDeleted { package: PackageId, actor: Option<UserId>, version_count: u64, storage_bytes: u64, at: UnixTime },
    /// `package_registry.package_version_deleted`.
    VersionDeleted { package: PackageId, version: VersionId, actor: Option<UserId>, size: u64, files_count: u64, bulk: bool, at: UnixTime },
    /// `package_registry.package_published` with `republished: true`.
    PackageRestored { package: PackageId, actor: Option<UserId>, version_count: u64, total_size: u64, deleted_name: String, at: UnixTime },
    /// `package_registry.package_version_published` with `republished: true`.
    VersionRestored { package: PackageId, version: VersionId, actor: Option<UserId>, size: u64, files_count: u64, bulk: bool, deleted_name: String, at: UnixTime },
}

/// Rows to write and events to record, atomically.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub package: Option<Package>,
    pub versions: Vec<PackageVersion>,
    pub events: Vec<PackageEvent>,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        self.package.is_none() && self.versions.is_empty() && self.events.is_empty()
    }
}

fn granular(p: &Package) -> bool {
    matches!(p.access, AccessModel::Granular { .. })
}

/// `delete_blocked?` (package_version.rb:489-491): a public version with
/// more than [`PUBLIC_VERSION_DELETE_LIMIT`] downloads.
pub fn delete_blocked(ctx: &Ctx, v: &PackageVersion) -> bool {
    ctx.public && v.download_count > PUBLIC_VERSION_DELETE_LIMIT
}

fn active_versions<'a>(p: &Package, versions: &'a [PackageVersion]) -> impl Iterator<Item = &'a PackageVersion> {
    let (t, id) = (p.package_type, p.id);
    without_base_layer(t, versions).filter(move |v| v.package == id && !v.is_deleted())
}

// ------------------------------------------------------------------ packages

/// Preconditions of a package delete, before access control
/// (packages.rb:765-773, 819-821).
pub fn check_package_deletable(p: &Package) -> Result<(), PackageError> {
    if p.is_deleted() {
        return Err(PackageError::PackageNotFound);
    }
    if p.migration_in_progress && !granular(p) {
        return Err(PackageError::MigrationInProgress(MigrationOp::DeletePackage));
    }
    Ok(())
}

/// Soft-deletes a package and its active versions.
pub fn delete_package(p: &Package, versions: &[PackageVersion], ctx: &Ctx) -> Result<Change, PackageError> {
    check_package_deletable(p)?;
    let live: Vec<&PackageVersion> = versions.iter().filter(|v| v.package == p.id && !v.is_deleted()).collect();
    let counted: Vec<&&PackageVersion> = live.iter().filter(|v| !v.is_base_layer(p.package_type)).collect();
    if counted.iter().any(|v| delete_blocked(ctx, v)) {
        return Err(PackageError::PublicPackageDeleteBlocked);
    }
    let mut change = Change::default();
    let mut storage = 0;
    for v in &live {
        let mut v = (*v).clone();
        v.deleted_at = Some(ctx.now);
        v.updated_at = ctx.now;
        storage += v.storage_bytes();
        change.events.push(PackageEvent::VersionDeleted {
            package: p.id,
            version: v.id,
            actor: ctx.actor,
            size: v.storage_bytes(),
            files_count: v.files.len() as u64,
            bulk: true,
            at: ctx.now,
        });
        change.versions.push(v);
    }
    let mut pkg = p.clone();
    pkg.original_name = Some(p.name.clone());
    pkg.name = name::deleted_name(&ctx.token);
    pkg.deleted_at = Some(ctx.now);
    pkg.updated_at = ctx.now;
    change.events.push(PackageEvent::PackageDeleted {
        package: p.id,
        actor: ctx.actor,
        version_count: counted.len() as u64,
        storage_bytes: storage,
        at: ctx.now,
    });
    change.package = Some(pkg);
    Ok(change)
}

/// Picks the deleted package a restore request means.
///
/// `candidates` are the owner's deleted packages of the requested type whose
/// original name is the requested name; `active` is the owner's live
/// package with that name, if any.
///
/// - Repository-backed (packages.rb:866-900): a token matches the whole
///   deleted name; without one, more than one candidate is a 409; with none,
///   a live package of that name is the 409 "An active package already
///   exists", else 404.
/// - Granular (packages.rb:947-965): candidates past the restore window are
///   gone (purged); a token matches a substring; more than one candidate is a
///   409; none is 404.
pub fn select_restore_target<'a>(
    candidates: &[&'a Package],
    token: Option<&str>,
    active: Option<&Package>,
    granular_registry: bool,
    now: UnixTime,
) -> Result<&'a Package, PackageError> {
    let pool: Vec<&'a Package> = candidates
        .iter()
        .copied()
        .filter(|p| p.is_deleted())
        .filter(|p| !granular_registry || p.deleted_at.is_some_and(|d| within_restore_window(d, now)))
        .collect();
    let found = match token {
        Some(t) => pool.iter().copied().find(|p| name::matches_restore_token(&p.name, t, granular_registry)),
        None => {
            if pool.len() > 1 {
                return Err(PackageError::MultipleDeletedMatches);
            }
            pool.first().copied()
        }
    };
    match found {
        Some(p) => Ok(p),
        None if !granular_registry && active.is_some() => Err(PackageError::ActivePackageExists),
        None => Err(PackageError::PackageNotFound),
    }
}

/// Restores a deleted package and the versions deleted with it.
/// `name_taken` is whether another live package of the same type already
/// uses the original name.
pub fn restore_package(p: &Package, versions: &[PackageVersion], name_taken: bool, ctx: &Ctx) -> Result<Change, PackageError> {
    if p.migration_in_progress && !granular(p) {
        return Err(PackageError::MigrationInProgress(MigrationOp::RestorePackage));
    }
    if name_taken {
        return Err(if granular(p) {
            PackageError::ActiveVersionExists { package_restore: true }
        } else {
            PackageError::ActivePackageExists
        });
    }
    let Some(deleted_at) = p.deleted_at else { return Ok(Change::default()) };
    if !within_restore_window(deleted_at, ctx.now) {
        return Err(if granular(p) { PackageError::PackageNotFound } else { PackageError::RestoreWindowExpired });
    }
    let mut change = Change::default();
    let mut total = 0;
    let mut count = 0;
    for v in versions.iter().filter(|v| v.package == p.id && v.deleted_at == Some(deleted_at)) {
        let mut v = v.clone();
        let deleted_name = v.name.clone();
        if let Some(orig) = v.original_name.take() {
            v.name = orig;
        }
        v.deleted_at = None;
        v.updated_at = ctx.now;
        total += v.storage_bytes();
        count += 1;
        change.events.push(PackageEvent::VersionRestored {
            package: p.id,
            version: v.id,
            actor: ctx.actor,
            size: v.storage_bytes(),
            files_count: v.files.len() as u64,
            bulk: true,
            deleted_name,
            at: ctx.now,
        });
        change.versions.push(v);
    }
    let mut pkg = p.clone();
    let deleted_name = std::mem::replace(&mut pkg.name, p.original_name.clone().unwrap_or_else(|| p.name.clone()));
    pkg.original_name = None;
    pkg.deleted_at = None;
    pkg.updated_at = ctx.now;
    change.events.push(PackageEvent::PackageRestored {
        package: p.id,
        actor: ctx.actor,
        version_count: count,
        total_size: total,
        deleted_name,
        at: ctx.now,
    });
    change.package = Some(pkg);
    Ok(change)
}

// ------------------------------------------------------------------ versions

/// The repository-backed registry refuses to delete a package's only
/// version, counting deleted versions too
/// (`package.package_versions.exclude_docker_base_layer.count == 1`,
/// packages.rb:1258-1260). Runs before access control, as in legacy.
pub fn check_not_last_version(p: &Package, versions: &[PackageVersion]) -> Result<(), PackageError> {
    if granular(p) {
        return Ok(());
    }
    let n = without_base_layer(p.package_type, versions).filter(|v| v.package == p.id).count();
    if n == 1 {
        return Err(PackageError::LastVersion);
    }
    Ok(())
}

/// What a version delete did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionDeletion {
    /// The version was deleted (and, for the repository-backed registry,
    /// the package too when it was the last live version).
    Version(Change),
    /// Granular non-container package with fewer than two versions: the
    /// whole package was deleted instead (packages.rb:1341-1344).
    Package(Change),
}

impl VersionDeletion {
    pub fn change(&self) -> &Change {
        match self {
            VersionDeletion::Version(c) | VersionDeletion::Package(c) => c,
        }
    }
}

fn find_version(p: &Package, versions: &[PackageVersion], id: VersionId) -> Option<PackageVersion> {
    versions.iter().find(|v| v.id == id && v.package == p.id).cloned()
}

/// Deletes one version.
pub fn delete_version(p: &Package, versions: &[PackageVersion], id: VersionId, ctx: &Ctx) -> Result<VersionDeletion, PackageError> {
    let v = find_version(p, versions, id).filter(|v| !v.is_deleted()).ok_or(PackageError::VersionNotFound)?;
    if granular(p) {
        let live: Vec<&PackageVersion> = active_versions(p, versions).collect();
        if p.package_type == PackageType::Container {
            let tagged = live.iter().filter(|v| !v.tags.is_empty()).count();
            if tagged == 1 && !v.tags.is_empty() {
                return Err(PackageError::LastTaggedVersion);
            }
        } else if live.len() < 2 {
            return delete_package(p, versions, ctx).map(VersionDeletion::Package);
        }
    } else if v.migration_in_progress {
        return Err(PackageError::MigrationInProgress(MigrationOp::DeleteVersion));
    }
    if delete_blocked(ctx, &v) {
        return Err(PackageError::PublicVersionDeleteBlocked);
    }

    let mut change = Change::default();
    let mut deleted = v.clone();
    deleted.original_name = Some(v.name.clone());
    deleted.name = name::deleted_name(&ctx.token);
    deleted.deleted_at = Some(ctx.now);
    deleted.deleted_by = ctx.actor;
    deleted.updated_at = ctx.now;
    let moved_tags = std::mem::take(&mut deleted.tags);
    change.events.push(PackageEvent::VersionDeleted {
        package: p.id,
        version: v.id,
        actor: ctx.actor,
        size: v.storage_bytes(),
        files_count: v.files.len() as u64,
        bulk: false,
        at: ctx.now,
    });
    change.versions.push(deleted);

    let remaining: Vec<&PackageVersion> = versions
        .iter()
        .filter(|o| o.package == p.id && o.id != v.id && !o.is_deleted())
        .collect();

    // `delete_docker_base_layer_if_last_version` (package_version.rb:520-526).
    if p.package_type == PackageType::Docker && !granular(p) && remaining.len() == 1 && remaining[0].is_base_layer(p.package_type) {
        let mut base = remaining[0].clone();
        base.original_name = Some(base.name.clone());
        base.name = name::deleted_name(&format!("{}-base", ctx.token));
        base.deleted_at = Some(ctx.now);
        base.deleted_by = ctx.actor;
        base.updated_at = ctx.now;
        change.versions.push(base);
    }

    let remaining_live: Vec<&PackageVersion> =
        remaining.iter().copied().filter(|o| !o.is_base_layer(p.package_type)).collect();

    // `retag_latest_npm_version` (package_version.rb:497-512): the `latest`
    // tag moves to the newest remaining version.
    if p.package_type.keeps_latest_tag() && moved_tags.iter().any(|t| t == "latest") {
        if let Some(newest) = remaining_live.iter().max_by_key(|o| (o.created_at, o.id)) {
            let mut n = (*newest).clone();
            if !n.tags.iter().any(|t| t == "latest") {
                n.tags.push("latest".into());
                n.updated_at = ctx.now;
                change.versions.push(n);
            }
        }
    }

    // Deleting the last version also deletes a repository-backed package
    // (package_version.rb:371-380).
    if !granular(p) && remaining_live.is_empty() {
        let mut pkg = p.clone();
        pkg.original_name = Some(p.name.clone());
        pkg.name = name::deleted_name(&ctx.token);
        pkg.deleted_at = Some(ctx.now);
        pkg.updated_at = ctx.now;
        change.events.push(PackageEvent::PackageDeleted {
            package: p.id,
            actor: ctx.actor,
            version_count: 0,
            storage_bytes: 0,
            at: ctx.now,
        });
        change.package = Some(pkg);
    }
    Ok(VersionDeletion::Version(change))
}

/// Restores one version.
pub fn restore_version(p: &Package, versions: &[PackageVersion], id: VersionId, ctx: &Ctx) -> Result<Change, PackageError> {
    if granular(p) && p.is_deleted() {
        return Err(PackageError::PackageNotFound);
    }
    let v = find_version(p, versions, id).ok_or(PackageError::VersionNotFound)?;
    if !granular(p) && v.migration_in_progress {
        return Err(PackageError::MigrationInProgress(MigrationOp::RestoreVersion));
    }
    if let Some(orig) = v.original_name.as_deref() {
        let clash = versions.iter().any(|o| o.package == p.id && o.id != v.id && o.name == orig);
        if clash {
            return Err(if granular(p) {
                PackageError::ActiveVersionExists { package_restore: false }
            } else {
                PackageError::VersionConflict
            });
        }
    }
    let Some(deleted_at) = v.deleted_at else { return Ok(Change::default()) };
    if granular(p) && !within_restore_window(deleted_at, ctx.now) {
        return Err(PackageError::VersionNotFound);
    }
    if p.is_deleted() {
        return Err(PackageError::PackageDeleted);
    }
    let mut r = v.clone();
    let deleted_name = r.name.clone();
    if let Some(orig) = r.original_name.take() {
        r.name = orig;
    }
    r.deleted_at = None;
    r.updated_at = ctx.now;
    let change = Change {
        package: None,
        events: vec![PackageEvent::VersionRestored {
            package: p.id,
            version: r.id,
            actor: ctx.actor,
            size: r.storage_bytes(),
            files_count: r.files.len() as u64,
            bulk: false,
            deleted_name,
            at: ctx.now,
        }],
        versions: vec![r],
    };
    Ok(change)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::fixtures::{package, version};
    use crate::visibility::Visibility;

    const DAY: i64 = UnixTime::DAY;

    fn ctx(public: bool) -> Ctx {
        Ctx { actor: Some(UserId(1)), now: UnixTime(1000 * DAY), public, token: "tok".into() }
    }

    fn granular_pkg(id: u64, t: PackageType) -> Package {
        let mut p = package(id, AccessModel::Granular { visibility: Visibility::Public, inherit_from_repository: false });
        p.package_type = t;
        p
    }

    #[test]
    fn window_is_thirty_days_inclusive() {
        let now = UnixTime(100 * DAY);
        assert!(within_restore_window(UnixTime(70 * DAY), now));
        assert!(!within_restore_window(UnixTime(70 * DAY - 1), now));
    }

    #[test]
    fn delete_package_threshold_applies_only_to_public() {
        let p = package(1, AccessModel::Repository);
        let mut v = version(1, 1, "1.0.0");
        v.download_count = 5001;
        let vs = vec![v.clone(), version(2, 1, "1.0.1")];
        assert_eq!(delete_package(&p, &vs, &ctx(true)), Err(PackageError::PublicPackageDeleteBlocked));
        let c = delete_package(&p, &vs, &ctx(false)).unwrap();
        let pkg = c.package.unwrap();
        assert_eq!(pkg.name, "deleted_tok");
        assert_eq!(pkg.original_name.as_deref(), Some("pkg1"));
        assert_eq!(c.versions.len(), 2);
        assert!(c.versions.iter().all(|v| v.deleted_at == Some(ctx(false).now)));
        // Exactly the limit is still deletable.
        v.download_count = 5000;
        assert!(delete_package(&p, &[v], &ctx(true)).is_ok());
    }

    #[test]
    fn delete_refuses_deleted_and_migrating() {
        let mut p = package(1, AccessModel::Repository);
        p.migration_in_progress = true;
        assert_eq!(check_package_deletable(&p), Err(PackageError::MigrationInProgress(MigrationOp::DeletePackage)));
        p.deleted_at = Some(UnixTime(1));
        assert_eq!(check_package_deletable(&p), Err(PackageError::PackageNotFound));
    }

    #[test]
    fn restore_round_trip_and_window() {
        let p = package(1, AccessModel::Repository);
        let mut vs = vec![version(1, 1, "1.0.0"), version(2, 1, "0.9.0")];
        // Version 2 was deleted on its own earlier: it stays deleted.
        vs[1].deleted_at = Some(UnixTime(5));
        vs[1].original_name = Some("0.9.0".into());
        vs[1].name = "deleted_old".into();
        let c = ctx(false);
        let del = delete_package(&p, &vs, &c).unwrap();
        let deleted = del.package.clone().unwrap();
        let mut after: Vec<PackageVersion> = vs.clone();
        for v in &del.versions {
            *after.iter_mut().find(|o| o.id == v.id).unwrap() = v.clone();
        }
        let later = Ctx { now: UnixTime(c.now.0 + 10 * DAY), ..c.clone() };
        let r = restore_package(&deleted, &after, false, &later).unwrap();
        let pkg = r.package.unwrap();
        assert_eq!(pkg.name, "pkg1");
        assert_eq!(pkg.deleted_at, None);
        assert_eq!(r.versions.len(), 1);
        assert_eq!(r.versions[0].id, VersionId(1));

        assert_eq!(restore_package(&deleted, &after, true, &later), Err(PackageError::ActivePackageExists));
        let too_late = Ctx { now: UnixTime(c.now.0 + 31 * DAY), ..c.clone() };
        assert_eq!(restore_package(&deleted, &after, false, &too_late), Err(PackageError::RestoreWindowExpired));
        let mut g = deleted.clone();
        g.access = AccessModel::Granular { visibility: Visibility::Private, inherit_from_repository: false };
        assert_eq!(restore_package(&g, &after, false, &too_late), Err(PackageError::PackageNotFound));
        assert_eq!(restore_package(&g, &after, true, &later), Err(PackageError::ActiveVersionExists { package_restore: true }));
        // Not deleted: no-op.
        assert!(restore_package(&p, &vs, false, &later).unwrap().is_empty());
    }

    #[test]
    fn restore_target_selection() {
        let now = UnixTime(100 * DAY);
        let mut a = package(1, AccessModel::Repository);
        a.name = "deleted_aaa".into();
        a.original_name = Some("x".into());
        a.deleted_at = Some(UnixTime(99 * DAY));
        let mut b = a.clone();
        b.id = PackageId(2);
        b.name = "deleted_bbb".into();
        let live = package(3, AccessModel::Repository);
        assert_eq!(select_restore_target(&[&a, &b], None, None, false, now), Err(PackageError::MultipleDeletedMatches));
        assert_eq!(select_restore_target(&[&a, &b], Some("bbb"), None, false, now).unwrap().id, PackageId(2));
        assert_eq!(select_restore_target(&[&a, &b], Some("bb"), None, false, now), Err(PackageError::PackageNotFound));
        assert_eq!(select_restore_target(&[&a, &b], Some("bb"), None, true, now).unwrap().id, PackageId(2));
        assert_eq!(select_restore_target(&[], None, Some(&live), false, now), Err(PackageError::ActivePackageExists));
        assert_eq!(select_restore_target(&[], None, Some(&live), true, now), Err(PackageError::PackageNotFound));
        let old = Package { deleted_at: Some(UnixTime(10 * DAY)), ..a.clone() };
        assert_eq!(select_restore_target(&[&old], None, None, true, now), Err(PackageError::PackageNotFound));
        assert_eq!(select_restore_target(&[&old], None, None, false, now).unwrap().id, PackageId(1));
    }

    #[test]
    fn v1_last_version_counts_deleted_versions() {
        let p = package(1, AccessModel::Repository);
        let one = vec![version(1, 1, "1.0.0")];
        assert_eq!(check_not_last_version(&p, &one), Err(PackageError::LastVersion));
        let mut two = vec![version(1, 1, "1.0.0"), version(2, 1, "2.0.0")];
        two[1].deleted_at = Some(UnixTime(1));
        assert_eq!(check_not_last_version(&p, &two), Ok(()));
    }

    #[test]
    fn v1_deleting_last_live_version_deletes_package() {
        let p = package(1, AccessModel::Repository);
        let mut vs = vec![version(1, 1, "1.0.0"), version(2, 1, "2.0.0")];
        vs[1].deleted_at = Some(UnixTime(1));
        let d = delete_version(&p, &vs, VersionId(1), &ctx(false)).unwrap();
        let c = d.change();
        assert!(c.package.as_ref().unwrap().is_deleted());
        assert_eq!(c.versions[0].original_name.as_deref(), Some("1.0.0"));
        assert_eq!(c.versions[0].deleted_by, Some(UserId(1)));
        assert_eq!(delete_version(&p, &vs, VersionId(2), &ctx(false)), Err(PackageError::VersionNotFound));
    }

    #[test]
    fn version_threshold_and_migration() {
        let p = package(1, AccessModel::Repository);
        let mut vs = vec![version(1, 1, "1.0.0"), version(2, 1, "2.0.0")];
        vs[0].download_count = 9000;
        assert_eq!(delete_version(&p, &vs, VersionId(1), &ctx(true)), Err(PackageError::PublicVersionDeleteBlocked));
        assert!(delete_version(&p, &vs, VersionId(1), &ctx(false)).is_ok());
        vs[1].migration_in_progress = true;
        assert_eq!(
            delete_version(&p, &vs, VersionId(2), &ctx(false)),
            Err(PackageError::MigrationInProgress(MigrationOp::DeleteVersion))
        );
    }

    #[test]
    fn granular_last_version_rules() {
        let npm = granular_pkg(1, PackageType::Npm);
        let vs = vec![version(1, 1, "1.0.0")];
        match delete_version(&npm, &vs, VersionId(1), &ctx(false)).unwrap() {
            VersionDeletion::Package(c) => assert!(c.package.unwrap().is_deleted()),
            other => panic!("{other:?}"),
        }
        let mut vs2 = vec![version(1, 1, "1.0.0"), version(2, 1, "1.1.0")];
        vs2[1].tags = vec!["latest".into()];
        vs2[1].created_at = UnixTime(200);
        let d = delete_version(&npm, &vs2, VersionId(2), &ctx(false)).unwrap();
        let c = d.change();
        assert!(c.package.is_none());
        // `latest` moved to 1.0.0.
        assert!(c.versions.iter().any(|v| v.id == VersionId(1) && v.tags == vec!["latest".to_string()]));

        let ctr = granular_pkg(2, PackageType::Container);
        let mut cv = vec![version(5, 2, "sha256:a"), version(6, 2, "sha256:b")];
        cv[0].tags = vec!["v1".into()];
        assert_eq!(delete_version(&ctr, &cv, VersionId(5), &ctx(false)), Err(PackageError::LastTaggedVersion));
        assert!(matches!(delete_version(&ctr, &cv, VersionId(6), &ctx(false)), Ok(VersionDeletion::Version(_))));
    }

    #[test]
    fn version_restore_rules() {
        let p = package(1, AccessModel::Repository);
        let mut vs = vec![version(1, 1, "deleted_x"), version(2, 1, "2.0.0")];
        vs[0].original_name = Some("1.0.0".into());
        vs[0].deleted_at = Some(UnixTime(1));
        let c = restore_version(&p, &vs, VersionId(1), &ctx(false)).unwrap();
        assert_eq!(c.versions[0].name, "1.0.0");
        assert!(restore_version(&p, &vs, VersionId(2), &ctx(false)).unwrap().is_empty());
        assert_eq!(restore_version(&p, &vs, VersionId(9), &ctx(false)), Err(PackageError::VersionNotFound));

        vs[1].name = "1.0.0".into();
        assert_eq!(restore_version(&p, &vs, VersionId(1), &ctx(false)), Err(PackageError::VersionConflict));
        let g = granular_pkg(1, PackageType::Npm);
        assert_eq!(
            restore_version(&g, &vs, VersionId(1), &ctx(false)),
            Err(PackageError::ActiveVersionExists { package_restore: false })
        );
        vs[1].name = "2.0.0".into();

        let mut deleted_pkg = p.clone();
        deleted_pkg.deleted_at = Some(UnixTime(1));
        assert_eq!(restore_version(&deleted_pkg, &vs, VersionId(1), &ctx(false)), Err(PackageError::PackageDeleted));
        // Granular versions past the window are purged.
        assert_eq!(restore_version(&g, &vs, VersionId(1), &ctx(false)), Err(PackageError::VersionNotFound));
    }
}
