//! Legacy enum values and discriminators, each with its definition (paths
//! relative to `/work/decoded`), plus the pure codecs for them.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};

use gitvault_apps::permissions::{self as app_perms, ResourceGroup};
use gitvault_apps::{Account, AccountKind, AppState, Level, Visibility};
use gitvault_core::StorageError;

use crate::credentials::bad_data;

/// `enum :action, { read: 0, write: 1, admin: 2 }` for `permissions` rows
/// (packages/apps/app/models/permission.rb:31) and, through `Ability.actions`,
/// for `default_integration_permissions`
/// (packages/apps/app/models/default_integration_permission.rb:127;
/// packages/app_security/app/models/ability.rb:53).
pub mod action {
    pub const READ: i64 = 0;
    pub const WRITE: i64 = 1;
    pub const ADMIN: i64 = 2;
}

pub fn level(v: i64) -> Result<Level, StorageError> {
    match v {
        action::READ => Ok(Level::Read),
        action::WRITE => Ok(Level::Write),
        action::ADMIN => Ok(Level::Admin),
        other => Err(bad_data(format!("unknown permission action {other}"))),
    }
}

pub fn level_value(l: Level) -> i64 {
    match l {
        Level::Read => action::READ,
        Level::Write => action::WRITE,
        Level::Admin => action::ADMIN,
    }
}

/// `enum :priority, { indirect: 0, direct: 1 }` (permission.rb:32). Rows this
/// crate writes are direct.
pub const PRIORITY_DIRECT: i64 = 1;

/// `OauthApplication::PERSONAL_TOKENS_APPLICATION_ID = 0`
/// (packages/app_security/app/models/oauth_application.rb:73);
/// `personal_access_token?` (packages/oauth_access_tokens/app/models/oauth_access.rb:438-440).
pub const PERSONAL_TOKENS_APPLICATION_ID: i64 = 0;

/// `oauth_accesses.application_type` values (oauth_access.rb:234, :239, :1105-1111).
pub mod application_type {
    pub const OAUTH_APPLICATION: &str = "OauthApplication";
    pub const INTEGRATION: &str = "Integration";
}

/// Tokens created before this instant (2021-04-05T00:00:00Z) are the 40 hex
/// character format (`TokenKind::LegacyHex` in gitvault-auth).
pub const PREFIXED_TOKENS_SINCE: u64 = 1_617_580_800;

/// `authentication_tokens.authenticatable_type`
/// (enum column, db/lodge-structure.sql:5).
pub mod authenticatable_type {
    pub const INSTALLATION: &str = "IntegrationInstallation";
    pub const SCOPED: &str = "ScopedIntegrationInstallation";
    pub const SITE_SCOPED: &str = "SiteScopedIntegrationInstallation";
}

/// `permissions.actor_type` values used here (permission.rb:2-12).
pub mod actor_type {
    pub const INSTALLATION: &str = "IntegrationInstallation";
    pub const USER_GRANT: &str = "UserProgrammaticAccessGrant";
    pub const ORG_GRANT: &str = "OrganizationProgrammaticAccessGrant";
}

/// `hook_event_subscriptions.subscriber_type` (polymorphic `as: :subscriber`:
/// packages/apps/app/models/integration_version.rb:29-33,
/// integration_installation.rb:62-63).
pub mod subscriber_type {
    pub const VERSION: &str = "IntegrationVersion";
    pub const INSTALLATION: &str = "IntegrationInstallation";
}

/// `REPO_SELECTION_ALL` / `REPO_SELECTION_SELECTED`
/// (packages/apps/app/models/programmatic_actor/permission_grantable.rb:9-10),
/// stored in `integration_installations.repository_selection_cache`.
pub const REPO_SELECTION_ALL: &str = "all";
pub const REPO_SELECTION_SELECTED: &str = "selected";

/// `enum :visibility, { public_visibility: 0, private_visibility: 1,
/// internal_visibility: 2 }` (packages/apps/app/models/integration/visibility_dependency.rb:18).
pub fn visibility(v: i64) -> Result<Visibility, StorageError> {
    match v {
        0 => Ok(Visibility::Public),
        1 => Ok(Visibility::Private),
        2 => Ok(Visibility::Internal),
        other => Err(bad_data(format!("unknown integration visibility {other}"))),
    }
}

/// `enum :state, { active: 0, suspended: 1 }` (packages/apps/app/models/integration.rb:1536).
pub fn app_state(v: i64, reason: Option<String>) -> Result<AppState, StorageError> {
    match v {
        0 => Ok(AppState::Active),
        1 => Ok(AppState::Suspended {
            reason: reason.unwrap_or_default(),
        }),
        other => Err(bad_data(format!("unknown integration state {other}"))),
    }
}

/// A polymorphic account reference (`owner_type`/`target_type`). Rails stores
/// the STI base class, so organizations appear as `User`
/// (`target_type=`, integration_installation.rb:256-258); `users.type`
/// (`users_type`, from usersd) settles it. `Repository` owners
/// (`Integration::PolymorphicOwnerType`, integration.rb:124-131) are not modelled.
pub fn account(
    poly_type: &str,
    id: u64,
    users_type: Option<&str>,
) -> Result<Account, StorageError> {
    match poly_type {
        "Business" => Ok(Account::business(id)),
        "User" | "Organization" => match users_type {
            Some("User") => Ok(Account::user(id)),
            Some("Organization") => Ok(Account::org(id)),
            Some(other) => Err(bad_data(format!(
                "account {id} has unexpected users.type {other}"
            ))),
            None => Err(bad_data(format!("account {id} not found in users"))),
        },
        other => Err(bad_data(format!("unsupported account type {other}"))),
    }
}

/// The value written to a polymorphic `*_type` column (base class).
pub fn account_poly_type(kind: AccountKind) -> &'static str {
    match kind {
        AccountKind::User | AccountKind::Organization => "User",
        AccountKind::Business => "Business",
    }
}

// ---------------------------------------------------------------------------
// Fine-grained subject types (`permissions.subject_type`)
// ---------------------------------------------------------------------------

/// Ability-type prefixes: `Repository::Resources::INDIVIDUAL_ABILITY_TYPE_PREFIX`
/// and `ALL_ABILITY_TYPE_PREFIX` (packages/apps/app/models/repository/resources.rb:28-30),
/// `Organization` (organization/resources.rb:32), `User` (user/resources.rb:31),
/// `Business` (business/resources.rb:39). Decoded as in `Permission#subject`
/// (permission.rb:41-58): prefix = all segments but the last, resource = last.
pub mod prefix {
    pub const REPOSITORY: &str = "Repository";
    pub const ALL_REPOSITORIES: &str = "User/repositories";
    pub const ORGANIZATION: &str = "Organization";
    pub const USER: &str = "User";
    pub const BUSINESS: &str = "Business";
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    /// One repository (`Repository/<resource>`, subject_id = repo id).
    Repository(u64),
    /// All repositories of the owner (`User/repositories/<resource>`).
    AllRepositories(u64),
    Organization(u64),
    User(u64),
    Business(u64),
}

/// Splits a `subject_type` into its subject and resource name.
pub fn decode_subject(
    subject_type: &str,
    subject_id: u64,
) -> Result<(Subject, String), StorageError> {
    let (pre, resource) = subject_type
        .rsplit_once('/')
        .ok_or_else(|| bad_data(format!("subject_type {subject_type} has no resource")))?;
    let subject = match pre {
        prefix::REPOSITORY => Subject::Repository(subject_id),
        prefix::ALL_REPOSITORIES => Subject::AllRepositories(subject_id),
        prefix::ORGANIZATION => Subject::Organization(subject_id),
        prefix::USER => Subject::User(subject_id),
        prefix::BUSINESS => Subject::Business(subject_id),
        other => {
            return Err(bad_data(format!(
                "unsupported permission subject prefix {other}"
            )))
        }
    };
    Ok((subject, resource.to_owned()))
}

/// One `permissions` row as read: `(subject_type, subject_id, action)`.
pub type PermissionRow = (String, u64, i64);

/// Permissions and repository coverage decoded from a grantable's rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DecodedPermissions {
    /// Resource to the highest level granted.
    pub permissions: BTreeMap<String, Level>,
    pub all_repositories: bool,
    pub repository_ids: BTreeSet<u64>,
}

/// `permission_results` (permission_grantable.rb:61-77), keeping the highest
/// level when a resource has rows on several subjects.
pub fn decode_permissions(rows: &[PermissionRow]) -> Result<DecodedPermissions, StorageError> {
    let mut out = DecodedPermissions::default();
    for (st, sid, act) in rows {
        let (subject, resource) = decode_subject(st, *sid)?;
        let l = level(*act)?;
        match subject {
            Subject::AllRepositories(_) => out.all_repositories = true,
            Subject::Repository(id) => {
                out.repository_ids.insert(id);
            }
            _ => {}
        }
        let e = out.permissions.entry(resource).or_insert(l);
        if l > *e {
            *e = l;
        }
    }
    Ok(out)
}

/// The `permissions` rows `(subject_type, subject_id, action)` for a grant of
/// `perms` on `target`. Repository resources go on every selected repository,
/// or once on the owner with `User/repositories/` when `all`. A resource the
/// catalogue does not know cannot be placed and is an error.
pub fn encode_permissions(
    perms: &BTreeMap<String, Level>,
    target: Account,
    all_repositories: bool,
    repository_ids: &BTreeSet<u64>,
) -> Result<Vec<(String, u64, i64)>, StorageError> {
    let mut rows = Vec::new();
    for (resource, l) in perms {
        let a = level_value(*l);
        let group = app_perms::group_of(resource)
            .ok_or_else(|| bad_data(format!("unknown permission resource {resource}")))?;
        match group {
            ResourceGroup::Repository if all_repositories => rows.push((
                format!("{}/{resource}", prefix::ALL_REPOSITORIES),
                target.id,
                a,
            )),
            ResourceGroup::Repository => {
                for id in repository_ids {
                    rows.push((format!("{}/{resource}", prefix::REPOSITORY), *id, a));
                }
            }
            ResourceGroup::Organization => {
                rows.push((format!("{}/{resource}", prefix::ORGANIZATION), target.id, a))
            }
            ResourceGroup::User => {
                rows.push((format!("{}/{resource}", prefix::USER), target.id, a))
            }
            ResourceGroup::Business => {
                rows.push((format!("{}/{resource}", prefix::BUSINESS), target.id, a))
            }
        }
    }
    Ok(rows)
}

// ---------------------------------------------------------------------------
// Datetimes
// ---------------------------------------------------------------------------

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Unix seconds to a MySQL `DATETIME` literal in UTC (`to_formatted_s(:db)`).
pub fn format_datetime(unix: u64) -> String {
    let secs = unix as i64;
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
        s / 3600,
        s % 3600 / 60,
        s % 60
    )
}

/// A `DATETIME`/`DATETIME(6)` read as text (`CAST(col AS CHAR)`, UTC) to Unix
/// seconds. Fractional seconds are dropped.
pub fn parse_datetime(s: &str) -> Result<u64, StorageError> {
    let err = || bad_data(format!("bad datetime {s}"));
    let (date, time) = s.split_once(' ').ok_or_else(err)?;
    let time = time.split('.').next().unwrap_or(time);
    let d: Vec<i64> = date
        .split('-')
        .map(|p| p.parse().map_err(|_| err()))
        .collect::<Result<_, _>>()?;
    let t: Vec<i64> = time
        .split(':')
        .map(|p| p.parse().map_err(|_| err()))
        .collect::<Result<_, _>>()?;
    if d.len() != 3 || t.len() != 3 {
        return Err(err());
    }
    let days = days_from_civil(d[0], d[1], d[2]);
    let secs = days * 86_400 + t[0] * 3600 + t[1] * 60 + t[2];
    u64::try_from(secs).map_err(|_| err())
}

// ---------------------------------------------------------------------------
// oauth_accesses.raw_data (GitVault::ZSON)
// ---------------------------------------------------------------------------

/// `z.mtime = 1386109546` (lib/github/packers.rb:36).
const ZSON_MTIME: u32 = 1_386_109_546;

/// `scopes` from `raw_data`: `serialize_with_coder :raw_data,
/// Coders::OauthAccessCoder` (oauth_access.rb:376-384) through
/// `Coders::Handler` with `GitVault::ZSON` (packages/substrate/app/models/coders/handler.rb:12-27,
/// lib/github/packers.rb:28-47). Empty or NULL data, or no `scopes` key, is no
/// scopes (`Array(scopes)`).
pub fn decode_scopes(raw: Option<&[u8]>) -> Result<Vec<String>, StorageError> {
    let Some(raw) = raw.filter(|r| !r.is_empty()) else {
        return Ok(Vec::new());
    };
    let mut json = String::new();
    flate2::read::GzDecoder::new(raw)
        .read_to_string(&mut json)
        .map_err(|_| bad_data("oauth_accesses.raw_data is not gzip"))?;
    let v: serde_json::Value =
        serde_json::from_str(&json).map_err(|_| bad_data("oauth_accesses.raw_data is not JSON"))?;
    match v.get("scopes") {
        None | Some(serde_json::Value::Null) => Ok(Vec::new()),
        Some(serde_json::Value::Array(a)) => a
            .iter()
            .map(|s| {
                s.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| bad_data("non-string scope"))
            })
            .collect(),
        Some(_) => Err(bad_data("oauth_accesses.raw_data scopes is not an array")),
    }
}

/// `raw_data` for a token with `scopes`, as `ZSON.encode({scopes: [...]})`.
pub fn encode_scopes(scopes: &[String]) -> Vec<u8> {
    let json = serde_json::json!({ "scopes": scopes }).to_string();
    let mut enc = flate2::GzBuilder::new()
        .mtime(ZSON_MTIME)
        .write(Vec::new(), flate2::Compression::default());
    enc.write_all(json.as_bytes()).expect("write to Vec");
    enc.finish().expect("write to Vec")
}

// ---------------------------------------------------------------------------
// scoped_integration_installations.authorization_details (schema v1)
// ---------------------------------------------------------------------------

/// Version 1 of the authorization details JSON schema
/// (packages/apps/app/models/scoped_installations/authorization_details/schemas/v1.json).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorizationDetails {
    pub permissions: BTreeMap<String, Level>,
    /// `selections.repository`: `Some(true)` all, `Some(false)` subset, `None` absent.
    pub repository_all: Option<bool>,
    pub repository_ids: BTreeSet<u64>,
}

/// Encodes v1 details. `subject_types_and_actions` only knows `repository`,
/// `organization`, `codespace` and `business`, so user-group permissions
/// cannot be stored and are an error.
pub fn encode_authorization_details(
    d: &AuthorizationDetails,
    target: Account,
) -> Result<String, StorageError> {
    let mut groups: BTreeMap<&str, serde_json::Map<String, serde_json::Value>> = BTreeMap::new();
    for (resource, l) in &d.permissions {
        let key = match app_perms::group_of(resource) {
            Some(ResourceGroup::Repository) => "repository",
            Some(ResourceGroup::Organization) => "organization",
            Some(ResourceGroup::Business) => "business",
            Some(ResourceGroup::User) => {
                return Err(bad_data(format!(
                    "user permission {resource} has no scoped-installation encoding"
                )))
            }
            None => return Err(bad_data(format!("unknown permission resource {resource}"))),
        };
        groups
            .entry(key)
            .or_default()
            .insert(resource.clone(), level_value(*l).into());
    }
    let mut obj = serde_json::Map::new();
    obj.insert("version".into(), 1.into());
    let mut selections = serde_json::Map::new();
    let mut subject_ids = serde_json::Map::new();
    match d.repository_all {
        Some(true) => {
            selections.insert("repository".into(), "all".into());
        }
        Some(false) if !d.repository_ids.is_empty() => {
            selections.insert("repository".into(), "subset".into());
            subject_ids.insert(
                "repository".into(),
                d.repository_ids.iter().copied().collect::<Vec<_>>().into(),
            );
        }
        _ => {}
    }
    if groups.contains_key("organization") {
        selections.insert("organization".into(), "subset".into());
        subject_ids.insert("organization".into(), vec![target.id].into());
    }
    if groups.contains_key("business") {
        selections.insert("business".into(), "subset".into());
        subject_ids.insert("business".into(), vec![target.id].into());
    }
    if !selections.is_empty() {
        obj.insert("selections".into(), selections.into());
    }
    if !subject_ids.is_empty() {
        obj.insert("subject_ids".into(), subject_ids.into());
    }
    if !groups.is_empty() {
        let g: serde_json::Map<String, serde_json::Value> = groups
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.into()))
            .collect();
        obj.insert("subject_types_and_actions".into(), g.into());
    }
    Ok(serde_json::Value::Object(obj).to_string())
}

/// Decodes v1 details. `parent` repository selection is reported as `None`
/// (the caller resolves it from the parent installation); `codespace` and
/// `asymmetric` entries are not modelled and are an error.
pub fn decode_authorization_details(json: &str) -> Result<AuthorizationDetails, StorageError> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|_| bad_data("authorization_details is not JSON"))?;
    if v.get("version").and_then(|x| x.as_i64()) != Some(1) {
        return Err(bad_data("unsupported authorization_details version"));
    }
    if v.get("asymmetric").is_some() {
        return Err(bad_data(
            "asymmetric authorization_details are not supported",
        ));
    }
    let mut out = AuthorizationDetails {
        permissions: BTreeMap::new(),
        repository_all: None,
        repository_ids: BTreeSet::new(),
    };
    if let Some(sel) = v.get("selections").and_then(|s| s.as_object()) {
        if sel.contains_key("codespace") {
            return Err(bad_data(
                "codespace authorization_details are not supported",
            ));
        }
        out.repository_all = match sel.get("repository").and_then(|x| x.as_str()) {
            Some("all") => Some(true),
            Some("subset") => Some(false),
            Some("parent") | None => None,
            Some(other) => return Err(bad_data(format!("unknown repository selection {other}"))),
        };
    }
    if let Some(ids) = v
        .pointer("/subject_ids/repository")
        .and_then(|x| x.as_array())
    {
        for id in ids {
            out.repository_ids.insert(
                id.as_u64()
                    .ok_or_else(|| bad_data("bad repository subject id"))?,
            );
        }
    }
    if let Some(groups) = v
        .get("subject_types_and_actions")
        .and_then(|x| x.as_object())
    {
        for (group, resources) in groups {
            if !matches!(group.as_str(), "repository" | "organization" | "business") {
                return Err(bad_data(format!("unsupported subject type {group}")));
            }
            for (resource, a) in resources
                .as_object()
                .ok_or_else(|| bad_data("bad resources object"))?
            {
                let l = level(a.as_i64().ok_or_else(|| bad_data("bad action"))?)?;
                out.permissions.insert(resource.clone(), l);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_round_trip_and_reject_unknown() {
        for l in [Level::Read, Level::Write, Level::Admin] {
            assert_eq!(level(level_value(l)).unwrap(), l);
        }
        assert!(level(3).is_err());
    }

    #[test]
    fn integration_enums() {
        assert_eq!(visibility(0).unwrap(), Visibility::Public);
        assert_eq!(visibility(2).unwrap(), Visibility::Internal);
        assert!(visibility(9).is_err());
        assert_eq!(
            app_state(1, Some("spam".into())).unwrap(),
            AppState::Suspended {
                reason: "spam".into()
            }
        );
        assert!(app_state(2, None).is_err());
    }

    #[test]
    fn accounts_use_sti_type() {
        assert_eq!(
            account("User", 5, Some("Organization")).unwrap(),
            Account::org(5)
        );
        assert_eq!(account("User", 5, Some("User")).unwrap(), Account::user(5));
        assert_eq!(account("Business", 5, None).unwrap(), Account::business(5));
        assert!(account("User", 5, None).is_err());
        assert!(account("Repository", 5, None).is_err());
        assert_eq!(account_poly_type(AccountKind::Organization), "User");
    }

    #[test]
    fn datetimes_round_trip() {
        assert_eq!(format_datetime(0), "1970-01-01 00:00:00");
        assert_eq!(
            format_datetime(PREFIXED_TOKENS_SINCE),
            "2021-04-05 00:00:00"
        );
        for t in [0u64, 951_782_400, 1_700_000_123, 4_102_444_799] {
            assert_eq!(parse_datetime(&format_datetime(t)).unwrap(), t);
        }
        assert_eq!(
            parse_datetime("2021-04-05 00:00:01.123456").unwrap(),
            PREFIXED_TOKENS_SINCE + 1
        );
        assert!(parse_datetime("garbage").is_err());
    }

    #[test]
    fn scopes_round_trip_through_zson() {
        let s = vec!["repo".to_owned(), "read:org".to_owned()];
        let raw = encode_scopes(&s);
        assert_eq!(&raw[..2], &[0x1f, 0x8b]);
        assert_eq!(decode_scopes(Some(&raw)).unwrap(), s);
        assert!(decode_scopes(None).unwrap().is_empty());
        assert!(decode_scopes(Some(b"not gzip")).is_err());
    }

    #[test]
    fn subjects_decode_like_permission_subject() {
        assert_eq!(
            decode_subject("User/repositories/contents", 3).unwrap(),
            (Subject::AllRepositories(3), "contents".into())
        );
        assert_eq!(
            decode_subject("Repository/issues", 9).unwrap(),
            (Subject::Repository(9), "issues".into())
        );
        assert_eq!(
            decode_subject("Organization/members", 4).unwrap(),
            (Subject::Organization(4), "members".into())
        );
        assert!(decode_subject("ProtectedBranch/x", 1).is_err());
        assert!(decode_subject("nothing", 1).is_err());
    }

    #[test]
    fn permissions_encode_then_decode() {
        let mut perms = BTreeMap::new();
        perms.insert("contents".to_owned(), Level::Write);
        perms.insert("metadata".to_owned(), Level::Read);
        perms.insert("members".to_owned(), Level::Read);
        let ids: BTreeSet<u64> = [10, 11].into();
        let rows = encode_permissions(&perms, Account::org(7), false, &ids).unwrap();
        assert_eq!(rows.len(), 5);
        let d = decode_permissions(&rows).unwrap();
        assert_eq!(d.permissions, perms);
        assert!(!d.all_repositories);
        assert_eq!(d.repository_ids, ids);

        let rows = encode_permissions(&perms, Account::org(7), true, &BTreeSet::new()).unwrap();
        assert!(rows.contains(&("User/repositories/contents".into(), 7, 1)));
        assert!(decode_permissions(&rows).unwrap().all_repositories);

        let mut bad = BTreeMap::new();
        bad.insert("no_such_resource".to_owned(), Level::Read);
        assert!(encode_permissions(&bad, Account::org(7), true, &BTreeSet::new()).is_err());
    }

    #[test]
    fn decode_keeps_highest_level() {
        let rows = vec![
            ("Repository/contents".to_owned(), 1, 0),
            ("Repository/contents".to_owned(), 2, 1),
        ];
        assert_eq!(
            decode_permissions(&rows).unwrap().permissions["contents"],
            Level::Write
        );
    }

    #[test]
    fn authorization_details_round_trip() {
        let mut perms = BTreeMap::new();
        perms.insert("contents".to_owned(), Level::Read);
        perms.insert("members".to_owned(), Level::Write);
        let d = AuthorizationDetails {
            permissions: perms,
            repository_all: Some(false),
            repository_ids: [1, 2].into(),
        };
        let json = encode_authorization_details(&d, Account::org(9)).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["version"], 1);
        assert_eq!(v["selections"]["repository"], "subset");
        assert_eq!(v["subject_ids"]["organization"][0], 9);
        assert_eq!(v["subject_types_and_actions"]["repository"]["contents"], 0);
        assert_eq!(decode_authorization_details(&json).unwrap(), d);

        let parent = r#"{"version":1,"selections":{"repository":"parent"}}"#;
        assert_eq!(
            decode_authorization_details(parent).unwrap().repository_all,
            None
        );
        assert!(decode_authorization_details(r#"{"version":2}"#).is_err());
        assert!(decode_authorization_details(r#"{"version":1,"asymmetric":{}}"#).is_err());
    }

    #[test]
    fn user_permissions_cannot_be_scoped() {
        let Some(user_res) = ["blocking", "followers", "gpg_keys", "emails"]
            .into_iter()
            .find(|r| app_perms::group_of(r) == Some(ResourceGroup::User))
        else {
            return;
        };
        let mut perms = BTreeMap::new();
        perms.insert(user_res.to_owned(), Level::Read);
        let d = AuthorizationDetails {
            permissions: perms,
            repository_all: None,
            repository_ids: BTreeSet::new(),
        };
        assert!(encode_authorization_details(&d, Account::user(1)).is_err());
    }
}
