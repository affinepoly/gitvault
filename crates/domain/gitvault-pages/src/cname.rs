//! Custom domain rules (`Page::CName`, `page/c_name.rb`, and
//! `Page#normalize_cname`, `page.rb:1482`).

use crate::domain_name::to_ascii;
use crate::settings::PagesSettings;

/// `DOMAIN_BLOCKLIST` (`c_name.rb:7`), each with its `www.` variant.
pub const DOMAIN_BLOCKLIST: [&str; 22] = [
    "hackathonhowto.com",
    "gitvaultflow.com",
    "py.codeconf.com",
    "wyg.io",
    "svnhub.com",
    "gitvault.co.jp",
    "codeconf.com",
    "octoc.at",
    "octogatosconf.com",
    "git-merge.com",
    "blog.speakerdeck.com",
    "gitvaultuniverse.com",
    "gitvaultengineering.com",
    "choosealicense.com",
    "bear.ly",
    "b.logicalawesome.com",
    "gitvaultconstellation.com",
    "gitvaultindia.com",
    "gitvaultbrazil.com",
    "gitvaultbrasil.com",
    "analytics.gitvaultassets.com",
    "ghcc.gitvaultassets.com",
];

/// `GITVAULT_DOMAINS` (`c_name.rb:31`).
pub const GITVAULT_DOMAINS: [&str; 6] =
    ["gitvault.com", "gitvault.io", "gitvault.net", "gitvaultapp.com", "gitvault.page", "gitvaultusercontent.com"];

/// `Page#normalize_cname`: the first line, downcased, without an
/// `http(s)://` prefix, stripped, without a BOM, IDNA-encoded. Blank is `None`.
pub fn normalize_cname(cname: &str) -> Option<String> {
    if cname.trim().is_empty() {
        return None;
    }
    let first = cname.split('\n').next().unwrap_or("").to_lowercase();
    let without_scheme = match (first.find("https://"), first.find("http://")) {
        (Some(a), Some(b)) if b < a => first.replacen("http://", "", 1),
        (Some(_), _) => first.replacen("https://", "", 1),
        (None, Some(_)) => first.replacen("http://", "", 1),
        (None, None) => first,
    };
    let stripped = without_scheme.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\0');
    let stripped = stripped.strip_prefix('\u{feff}').unwrap_or(stripped);
    let out = to_ascii(stripped);
    (!out.trim().is_empty()).then_some(out)
}

/// What `Page::CName#validate` reads from the database, looked up by the
/// caller before validating.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CnameFacts {
    /// `page.owner.login`
    pub owner_login: String,
    /// `page.repository.owner.organization?`
    pub owner_is_org: bool,
    /// `page.owner.spammy?`
    pub owner_spammy: bool,
    /// `page.repository.name`
    pub repo_name: String,
    /// Another page uses the cname or its `www.` alternate
    /// (`validate_uniqueness`): `Some(true)` when that repository has the
    /// same owner.
    pub taken: Option<bool>,
    /// A verified or pending protected domain of the page owner covers the
    /// cname, its parent, or its `www` parent (`validate_not_protected`).
    pub protected_by_owner: bool,
    /// Such a protected domain exists for anyone.
    pub protected_by_anyone: bool,
}

/// `Page::InvalidCNAME` messages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidCname(pub String);

fn not_formatted_url(s: &PagesSettings) -> String {
    format!("{}/articles/troubleshooting-custom-domains/#gitvault-repository-setup-errors", s.help_url)
}

fn help_url(s: &PagesSettings) -> String {
    format!("{}/articles/setting-up-your-pages-site-repository/", s.help_url)
}

fn protected_help_url(s: &PagesSettings) -> String {
    format!(
        "{}/pages/configuring-a-custom-domain-for-your-gitvault-pages-site/verifying-your-custom-domain-for-gitvault-pages",
        s.help_url
    )
}

fn management_help_url(s: &PagesSettings) -> String {
    format!(
        "{}/pages/configuring-a-custom-domain-for-your-gitvault-pages-site/managing-a-custom-domain-for-your-gitvault-pages-site",
        s.help_url
    )
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `Page::CName.validate_format` (`c_name.rb:66`).
pub fn validate_format(s: &PagesSettings, cname: &str) -> Result<(), InvalidCname> {
    if cname.trim().is_empty() {
        return Ok(());
    }
    let chars: Vec<char> = cname.chars().collect();
    let shape = chars.len() >= 3
        && is_word(chars[0])
        && chars[1..chars.len() - 1].iter().all(|&c| is_word(c) || c == '-' || c == '.')
        && (is_word(chars[chars.len() - 1]) || chars[chars.len() - 1] == '-');
    if !shape || !cname.contains('.') || cname.contains("..") {
        return Err(InvalidCname(format!(
            "The custom domain `{cname}` is not properly formatted. See {} for more information.",
            not_formatted_url(s)
        )));
    }
    Ok(())
}

/// `#blocked_domain?`
pub fn blocked_domain(cname: &str) -> bool {
    DOMAIN_BLOCKLIST
        .iter()
        .any(|d| *d == cname || cname.strip_prefix("www.") == Some(d))
}

/// `#gitvault_domain?`
pub fn gitvault_domain(cname: &str) -> bool {
    let parts: Vec<&str> = cname.split('.').collect();
    if parts.len() < 2 {
        return false;
    }
    let last_two = parts[parts.len() - 2..].join(".");
    GITVAULT_DOMAINS.contains(&last_two.as_str())
}

fn in_use_message(s: &PagesSettings, cname: &str, f: &CnameFacts, same_owner: Option<bool>) -> String {
    if same_owner == Some(true) {
        let kind = if f.owner_is_org { "organization" } else { "account" };
        return format!(
            "The custom domain `{cname}` is already taken by another repository in your {kind}. Check out {} for information about how to remove this domain from the other repository.",
            management_help_url(s)
        );
    }
    format!(
        "The custom domain `{cname}` is already taken. If you are the owner of this domain, check out {} for information about how to verify and release this domain.",
        protected_help_url(s)
    )
}

/// `Page::CName#validate` (`c_name.rb:47`) on a normalized cname. Checks run
/// in the legacy order and the first failure is returned.
pub fn validate(s: &PagesSettings, cname: &str, f: &CnameFacts) -> Result<(), InvalidCname> {
    let present = !cname.trim().is_empty();
    // validate_length
    if present && cname.chars().count() > 255 {
        return Err(InvalidCname("The custom domain cannot exceed 255 characters.".into()));
    }
    validate_format(s, cname)?;
    // validate_not_ip
    let dotted_quad = {
        let parts: Vec<&str> = cname.split('.').collect();
        parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    };
    if dotted_quad || cname.chars().last().is_some_and(|c| c.is_ascii_digit()) {
        return Err(InvalidCname(format!(
            "Your custom domain cannot be an IP address. See {} for more information.",
            not_formatted_url(s)
        )));
    }
    // validate_not_double_www
    if cname.to_lowercase().starts_with("www.www.") {
        return Err(InvalidCname(format!(
            "Your custom domain cannot start with 'www.www.'. See {} for more information.",
            not_formatted_url(s)
        )));
    }
    // validate_uniqueness
    if present {
        if let Some(same) = f.taken {
            return Err(InvalidCname(in_use_message(s, cname, f, Some(same))));
        }
    }
    // validate_not_gitvault_com_cname
    if present && f.owner_login != "gitvault" && gitvault_domain(cname) {
        let repo_name = format!("{}.{}", f.owner_login, s.host_name_v2);
        let names = [repo_name.clone(), format!("{}.{}", f.owner_login, s.host_name_v1)];
        if names.iter().any(|n| n == cname) && names.contains(&f.repo_name) {
            return Err(InvalidCname(format!(
                "Your custom domain was ignored because this repository is automatically hosted from {repo_name} already. See {}",
                help_url(s)
            )));
        }
        return Err(InvalidCname(format!(
            "You cannot use custom domains ending with gitvault.io, gitvault.com, gitvault.net, gitvault.page, or gitvaultusercontent.com. Instead, create a repository named {repo_name}. See {}",
            help_url(s)
        )));
    }
    // validate_not_gitvault_owned_pages
    if blocked_domain(cname) && f.owner_login != "gitvault" {
        return Err(InvalidCname(in_use_message(s, cname, f, None)));
    }
    // validate_not_spammy
    if f.owner_spammy {
        return Err(InvalidCname("You cannot set a custom domain at this time.".into()));
    }
    // validate_not_protected
    if s.domain_protection && present && !f.protected_by_owner && f.protected_by_anyone {
        return Err(InvalidCname(format!(
            "You must verify your domain {cname} before being able to use it. Check out {} for more information.",
            protected_help_url(s)
        )));
    }
    Ok(())
}

/// `Page#cname_error` (`page.rb:1497`): the error for a raw cname, after
/// normalizing it. A blank cname is valid.
pub fn cname_error(s: &PagesSettings, raw: &str, f: &CnameFacts) -> Option<String> {
    let n = normalize_cname(raw).unwrap_or_default();
    validate(s, &n, f).err().map(|e| e.0)
}

/// The commit `Page#write_cname` makes on the pages branch (`page.rb:820`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CnameOp {
    Create,
    Update,
    Delete,
}

impl CnameOp {
    /// `"#{op} CNAME"`
    pub fn message(self) -> &'static str {
        match self {
            CnameOp::Create => "Create CNAME",
            CnameOp::Update => "Update CNAME",
            CnameOp::Delete => "Delete CNAME",
        }
    }
}

/// What `Page#write_cname` (`page.rb:805`) decides to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CnamePlan {
    /// Nothing changes (`return nil`).
    Skip,
    /// Commit the CNAME file, then rebuild without queuing a build.
    Commit { op: CnameOp, cname: Option<String> },
    /// The file already matches; only the column changes.
    Column(Option<String>),
}

/// Inputs to [`plan_write_cname`].
pub struct WriteCnameInput<'a> {
    pub requested: &'a str,
    /// `cname_from_blob`: the normalized CNAME file on the pages branch (the
    /// column for workflow builds).
    pub from_blob: Option<String>,
    /// `cname_exists?`
    pub file_exists: bool,
    /// The `cname` column.
    pub column: Option<&'a str>,
    /// `pages_ref.nil? && build_type != "workflow"`
    pub no_pages_ref: bool,
    pub disabled_by_plan: bool,
    pub ignore_blob_cname: bool,
}

/// `Page#write_cname`, without the side effects. Validation of a present new
/// cname is the caller's (`Page::CName.new(self, new_cname).validate`).
pub fn plan_write_cname(i: &WriteCnameInput<'_>) -> CnamePlan {
    let new = normalize_cname(i.requested);
    if i.no_pages_ref {
        return CnamePlan::Skip;
    }
    if new == i.from_blob && new.as_deref() == i.column {
        return CnamePlan::Skip;
    }
    if i.disabled_by_plan {
        return CnamePlan::Skip;
    }
    if new != i.from_blob && !i.ignore_blob_cname {
        let op = if !i.file_exists {
            CnameOp::Create
        } else if new.is_some() {
            CnameOp::Update
        } else {
            CnameOp::Delete
        };
        return CnamePlan::Commit { op, cname: new };
    }
    if new.as_deref() != i.column {
        return CnamePlan::Column(new);
    }
    CnamePlan::Skip
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> CnameFacts {
        CnameFacts { owner_login: "octo".into(), repo_name: "site".into(), ..Default::default() }
    }

    fn err(c: &str, f: &CnameFacts) -> String {
        validate(&PagesSettings::default(), c, f).unwrap_err().0
    }

    #[test]
    fn normalizes() {
        assert_eq!(normalize_cname("  HTTPS://Example.COM \nignored").as_deref(), Some("example.com"));
        assert_eq!(normalize_cname("   "), None);
        assert_eq!(normalize_cname("bücher.de").as_deref(), Some("xn--bcher-kva.de"));
    }

    #[test]
    fn messages() {
        let f = facts();
        assert_eq!(
            err("example", &f),
            "The custom domain `example` is not properly formatted. See https://docs.gitvault.com/articles/troubleshooting-custom-domains/#gitvault-repository-setup-errors for more information."
        );
        assert!(err("1.2.3.4", &f).starts_with("Your custom domain cannot be an IP address."));
        assert!(err("example.c0m1", &f).starts_with("Your custom domain cannot be an IP address."));
        assert!(err("www.www.example.com", &f).starts_with("Your custom domain cannot start with 'www.www.'."));
        assert!(err("foo.gitvault.io", &f).starts_with("You cannot use custom domains ending with gitvault.io"));
        let mut own = facts();
        own.repo_name = "octo.gitvault.io".into();
        assert!(err("octo.gitvault.io", &own).starts_with(
            "Your custom domain was ignored because this repository is automatically hosted from octo.gitvault.io already."
        ));
        assert!(err("www.codeconf.com", &f).starts_with("The custom domain `www.codeconf.com` is already taken."));
        let mut taken = facts();
        taken.taken = Some(true);
        assert!(err("example.com", &taken).contains("already taken by another repository in your account"));
        let mut spam = facts();
        spam.owner_spammy = true;
        assert_eq!(err("example.com", &spam), "You cannot set a custom domain at this time.");
        let mut prot = facts();
        prot.protected_by_anyone = true;
        assert!(err("example.com", &prot).starts_with("You must verify your domain example.com"));
        prot.protected_by_owner = true;
        assert!(validate(&PagesSettings::default(), "example.com", &prot).is_ok());
        assert_eq!(err(&format!("{}.com", "a".repeat(260)), &f), "The custom domain cannot exceed 255 characters.");
    }

    #[test]
    fn write_plan() {
        let base = WriteCnameInput {
            requested: "example.com",
            from_blob: None,
            file_exists: false,
            column: None,
            no_pages_ref: false,
            disabled_by_plan: false,
            ignore_blob_cname: false,
        };
        assert_eq!(
            plan_write_cname(&base),
            CnamePlan::Commit { op: CnameOp::Create, cname: Some("example.com".into()) }
        );
        let del = WriteCnameInput { requested: "", from_blob: Some("example.com".into()), file_exists: true, ..base };
        assert_eq!(plan_write_cname(&del), CnamePlan::Commit { op: CnameOp::Delete, cname: None });
        let wf = WriteCnameInput { ignore_blob_cname: true, from_blob: None, requested: "a.com", ..base };
        assert_eq!(plan_write_cname(&wf), CnamePlan::Column(Some("a.com".into())));
        let same = WriteCnameInput {
            from_blob: Some("example.com".into()),
            column: Some("example.com"),
            ..base
        };
        assert_eq!(plan_write_cname(&same), CnamePlan::Skip);
    }
}
