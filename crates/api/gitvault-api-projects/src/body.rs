//! Response bodies (`app/api/serializer/projects_v2_dependency.rb`). Field
//! order follows the legacy hashes.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Serialize;
use serde_json::value::RawValue;
use serde_json::Value;

use gitvault_api::shared::node_id::{msgpack_uint, node_id};
use gitvault_api::shared::time::xmlschema;
use gitvault_projects::field::Iteration;
use gitvault_projects::value::{render_number, RenderedNumber};
use gitvault_projects::{DataType, Field, Item, ItemContent, OwnerKind, Project, SelectOption, View};

use crate::{Account, ProjectsConfig};

/// `time(t)`: `Time#xmlschema` in UTC.
pub fn time(t: Option<i64>) -> Option<String> {
    t.map(xmlschema)
}

/// ActiveSupport's JSON encoding of a `Time` (milliseconds, `Z`), used where
/// legacy puts the raw attribute in a hash (`memex_content_hash`).
pub fn as_json_time(t: i64) -> String {
    let s = xmlschema(t);
    format!("{}.000Z", s.trim_end_matches('Z'))
}

/// Project-scoped global ids: templates `[org_prefix, owner_id, ...]` and
/// `[user_prefix, owner_id, ...]` (`app/platform/objects/project_v2*.rb`),
/// so the template index is 0 for organizations and 1 for users.
fn project_node_id(prefix: &str, owner: OwnerKind, ids: &[u64]) -> String {
    let mut buf = vec![0x90 | (ids.len() as u8 + 1)];
    msgpack_uint(&mut buf, if owner == OwnerKind::Organization { 0 } else { 1 });
    for id in ids {
        msgpack_uint(&mut buf, *id);
    }
    format!("{prefix}_{}", URL_SAFE_NO_PAD.encode(buf))
}

pub fn project_gid(p: &Project) -> String {
    project_node_id("PVT", p.owner.kind, &[p.owner.id, p.id])
}

pub fn item_gid(p: &Project, item_id: u64) -> String {
    project_node_id("PVTI", p.owner.kind, &[p.owner.id, p.id, item_id])
}

pub fn view_gid(p: &Project, view_id: u64) -> String {
    project_node_id("PVTV", p.owner.kind, &[p.owner.id, p.id, view_id])
}

/// Draft issues: `DI` with `[odi|udi, owner_id, project_id, draft_issue_id]`
/// (app/platform/objects/draft_issue.rb:14).
pub fn draft_gid(p: &Project, draft_id: u64) -> String {
    project_node_id("DI", p.owner.kind, &[p.owner.id, p.id, draft_id])
}

/// `PVTSSF` single-select, `PVTIF` iteration, `PVTMSF` multi-select,
/// `PVTF` otherwise.
pub fn field_gid(p: &Project, f: &Field) -> String {
    let prefix = match f.data_type {
        DataType::SingleSelect => "PVTSSF",
        DataType::Iteration => "PVTIF",
        DataType::MultiSelect => "PVTMSF",
        _ => "PVTF",
    };
    project_node_id(prefix, p.owner.kind, &[p.owner.id, p.id, f.id])
}

/// `build_project_base_path`: `/orgs/{login}/projectsV2/{n}` or `/users/...`.
pub fn base_path(owner: &Account, number: u64) -> String {
    let seg = match owner.kind {
        OwnerKind::Organization => "orgs",
        OwnerKind::User => "users",
    };
    format!("/{seg}/{}/projectsV2/{number}", owner.login)
}

pub fn project_api_url(cfg: &ProjectsConfig, owner: &Account, number: u64) -> String {
    format!("{}{}", cfg.api_base, base_path(owner, number))
}

/// `MemexProject#url`: `/orgs/{login}/projects/{n}` or `/users/...` on the web host.
pub fn project_html_url(cfg: &ProjectsConfig, owner: &Account, number: u64) -> String {
    let seg = match owner.kind {
        OwnerKind::Organization => "orgs",
        OwnerKind::User => "users",
    };
    format!("{}/{seg}/{}/projects/{number}", cfg.web_base, owner.login)
}

/// `simple_user_hash` (app/api/serializer/user_dependency.rb).
#[derive(Serialize)]
pub struct UserBody {
    login: String,
    id: u64,
    node_id: String,
    avatar_url: String,
    gravatar_id: &'static str,
    url: String,
    html_url: String,
    followers_url: String,
    following_url: String,
    gists_url: String,
    starred_url: String,
    subscriptions_url: String,
    organizations_url: String,
    repos_url: String,
    events_url: String,
    received_events_url: String,
    #[serde(rename = "type")]
    kind: &'static str,
    user_view_type: &'static str,
    site_admin: bool,
}

pub fn user(cfg: &ProjectsConfig, a: &Account) -> UserBody {
    let base = format!("{}/users/{}", cfg.api_base, a.login);
    let (prefix, kind) = match a.kind {
        OwnerKind::User => ("U", "User"),
        OwnerKind::Organization => ("O", "Organization"),
    };
    UserBody {
        login: a.login.clone(),
        id: a.id,
        node_id: node_id(prefix, a.id),
        avatar_url: format!("{}/u/{}?v=4", cfg.avatars_base, a.id),
        gravatar_id: "",
        url: base.clone(),
        html_url: format!("{}/{}", cfg.web_base, a.login),
        followers_url: format!("{base}/followers"),
        following_url: format!("{base}/following{{/other_user}}"),
        gists_url: format!("{base}/gists{{/gist_id}}"),
        starred_url: format!("{base}/starred{{/owner}}{{/repo}}"),
        subscriptions_url: format!("{base}/subscriptions"),
        organizations_url: format!("{base}/orgs"),
        repos_url: format!("{base}/repos"),
        events_url: format!("{base}/events{{/privacy}}"),
        received_events_url: format!("{base}/received_events"),
        kind,
        user_view_type: "public",
        site_admin: false,
    }
}

/// `projects_hash` (projects_v2_dependency.rb:92).
#[derive(Serialize)]
pub struct ProjectBody {
    id: u64,
    node_id: String,
    owner: Option<UserBody>,
    creator: Option<UserBody>,
    title: Option<String>,
    description: Option<String>,
    public: bool,
    closed_at: Option<String>,
    created_at: Option<String>,
    updated_at: Option<String>,
    number: u64,
    short_description: Option<String>,
    deleted_at: Option<String>,
    deleted_by: Option<UserBody>,
    state: &'static str,
    /// Status updates (`MemexProjectStatus`) are not ported: always null.
    latest_status_update: Option<Value>,
    is_template: bool,
}

pub fn project(
    cfg: &ProjectsConfig,
    p: &Project,
    owner: Option<&Account>,
    creator: Option<&Account>,
    deleted_by: Option<&Account>,
) -> ProjectBody {
    ProjectBody {
        id: p.id,
        node_id: project_gid(p),
        owner: owner.map(|a| user(cfg, a)),
        creator: creator.map(|a| user(cfg, a)),
        title: p.title.clone(),
        description: p.description.clone(),
        public: p.public,
        closed_at: time(p.closed_at),
        created_at: time(Some(p.created_at)),
        updated_at: time(Some(p.updated_at)),
        number: p.number,
        short_description: p.short_description.clone(),
        deleted_at: time(p.deleted_at),
        deleted_by: deleted_by.map(|a| user(cfg, a)),
        state: p.state(),
        latest_status_update: None,
        is_template: p.is_template,
    }
}

/// `{ raw:, html: }`.
#[derive(Serialize)]
pub struct RawHtml {
    raw: String,
    html: String,
}

impl RawHtml {
    pub fn new(raw: &str) -> Self {
        Self { raw: raw.to_owned(), html: render_text_html(raw) }
    }
}

/// `MemexProjectColumnValue.render_memex_text_column_html`. The Goomba
/// inline-markdown pipeline is not ported: text is HTML-escaped, which is
/// what its fast path returns for plain words.
pub fn render_text_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// `projects_v2_select_option_field_value_hash`.
#[derive(Serialize)]
pub struct OptionBody {
    id: String,
    name: RawHtml,
    description: RawHtml,
    color: String,
}

pub fn option(o: &SelectOption) -> OptionBody {
    OptionBody {
        id: o.id.clone(),
        name: RawHtml::new(&o.name),
        description: RawHtml::new(&o.description),
        color: o.color.clone(),
    }
}

/// `projects_v2_iteration_field_value_hash`.
#[derive(Serialize)]
pub struct IterationBody {
    id: String,
    start_date: String,
    duration: i64,
    title: RawHtml,
    completed: bool,
}

pub fn iteration(i: &Iteration, today_days: i64) -> IterationBody {
    IterationBody {
        id: i.id.clone(),
        start_date: i.start_date.clone(),
        duration: i.duration,
        title: RawHtml::new(&i.title),
        completed: i.completed(today_days),
    }
}

#[derive(Serialize)]
pub struct IterationConfigBody {
    start_day: Option<i64>,
    duration: Option<i64>,
    iterations: Vec<IterationBody>,
}

/// `projects_v2_fields_hash` (projects_v2_dependency.rb:178).
#[derive(Serialize)]
pub struct FieldBody {
    id: u64,
    name: String,
    data_type: &'static str,
    created_at: Option<String>,
    updated_at: Option<String>,
    node_id: String,
    project_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<Vec<OptionBody>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    configuration: Option<IterationConfigBody>,
}

pub fn field(cfg: &ProjectsConfig, p: &Project, owner: &Account, f: &Field, today_days: i64) -> FieldBody {
    let configuration = (f.data_type == DataType::Iteration).then(|| {
        let c = f.settings.iteration.clone().unwrap_or_default();
        IterationConfigBody {
            start_day: c.start_day,
            duration: c.duration,
            iterations: c.all().map(|i| iteration(i, today_days)).collect(),
        }
    });
    FieldBody {
        id: f.id,
        name: f.name.clone(),
        data_type: f.data_type.as_str(),
        created_at: time(Some(f.created_at)),
        updated_at: time(Some(f.updated_at)),
        node_id: field_gid(p, f),
        project_url: project_api_url(cfg, owner, p.number),
        options: (f.data_type == DataType::SingleSelect).then(|| f.settings.options.iter().map(option).collect()),
        configuration,
    }
}

/// `projects_v2_view_hash` (projects_v2_dependency.rb:146).
#[derive(Serialize)]
pub struct ViewBody {
    id: u64,
    number: u64,
    name: String,
    layout: &'static str,
    node_id: String,
    project_url: String,
    html_url: String,
    creator: Option<UserBody>,
    created_at: Option<String>,
    updated_at: Option<String>,
    filter: Option<String>,
    visible_fields: Vec<u64>,
    sort_by: Vec<(u64, &'static str)>,
    group_by: Vec<u64>,
    vertical_group_by: Vec<u64>,
}

pub fn view(cfg: &ProjectsConfig, p: &Project, owner: &Account, v: &View, creator: Option<&Account>) -> ViewBody {
    ViewBody {
        id: v.id,
        number: v.number,
        name: v.name.clone(),
        layout: v.layout.parameter(),
        node_id: view_gid(p, v.id),
        project_url: project_api_url(cfg, owner, p.number),
        html_url: format!("{}/views/{}", project_html_url(cfg, owner, p.number), v.number),
        creator: creator.map(|a| user(cfg, a)),
        created_at: time(Some(v.created_at)),
        updated_at: time(Some(v.updated_at)),
        filter: v.filter.clone(),
        visible_fields: v.visible_fields.clone(),
        sort_by: v.sort_by.iter().map(|(f, d)| (*f, d.as_str())).collect(),
        group_by: v.group_by.clone(),
        vertical_group_by: v.vertical_group_by.clone(),
    }
}

/// Draft content (`get_content_hash_for_item`, projects_v2_dependency.rb:350).
#[derive(Serialize)]
pub struct DraftBody {
    id: u64,
    body: Option<String>,
    created_at: String,
    updated_at: String,
    node_id: String,
    title: String,
    user: Option<UserBody>,
}

pub fn draft_content(cfg: &ProjectsConfig, p: &Project, item: &Item, creator: Option<&Account>) -> Option<Box<RawValue>> {
    let ItemContent::DraftIssue(d) = &item.content else { return None };
    let body = DraftBody {
        id: d.id,
        body: d.body.clone(),
        created_at: as_json_time(item.created_at),
        updated_at: as_json_time(item.updated_at),
        node_id: draft_gid(p, d.id),
        title: d.title.clone(),
        user: creator.map(|a| user(cfg, a)),
    };
    Some(raw(&body))
}

/// One entry of `fields` in `projects_item_hash`.
#[derive(Serialize)]
pub struct ItemFieldBody {
    pub id: u64,
    pub name: String,
    pub data_type: &'static str,
    pub value: Option<Box<RawValue>>,
}

/// `projects_item_hash` (projects_v2_dependency.rb:300).
#[derive(Serialize)]
pub struct ItemBody {
    pub id: u64,
    pub node_id: String,
    pub project_url: String,
    pub content: Option<Box<RawValue>>,
    pub content_type: &'static str,
    pub creator: Option<UserBody>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub archived_at: Option<String>,
    pub item_url: String,
    pub fields: Vec<ItemFieldBody>,
}

/// `simple_projects_item_hash` (projects_v2_dependency.rb:38).
#[derive(Serialize)]
pub struct SimpleItemBody {
    pub id: u64,
    pub node_id: String,
    pub content_type: &'static str,
    pub content: Option<Box<RawValue>>,
    pub creator: Option<UserBody>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub archived_at: Option<String>,
    pub project_url: String,
    pub item_url: String,
}

/// Serializes to raw JSON, keeping field order.
pub fn raw<T: Serialize + ?Sized>(v: &T) -> Box<RawValue> {
    serde_json::value::to_raw_value(v).expect("serializes")
}

/// A number field value: `JSON.parse(number_to_rounded(...))`.
pub fn number_value(n: f64) -> Value {
    match render_number(n) {
        RenderedNumber::Int(i) => Value::from(i),
        RenderedNumber::Float(f) => serde_json::Number::from_f64(f).map_or(Value::from(0), Value::Number),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(as_json_time(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(render_text_html("a <b>"), "a &lt;b&gt;");
        assert_eq!(number_value(2.0), Value::from(2));
        assert_eq!(number_value(1.5), serde_json::json!(1.5));
    }
}
