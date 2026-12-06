//! IdP-provided attributes of an identity or group.
//!
//! Legacy: `app/platform/provisioning/user_data.rb` (an ordered list of
//! `{name, value, metadata}` maps, stored one row each in
//! `external_identity_attributes`), `scim_user_data.rb` (loading a SCIM
//! User body and rendering it back), `attribute_mapped_user_data.rb` (the
//! default attribute mapping) and `scim_group_data.rb`.
//!
//! Custom attribute mappings (`attribute_mapping:`) are not ported; the
//! default mapping is used everywhere.

use crate::json::Json;

/// One attribute. Values are kept as JSON because patch operations can store
/// any value; loaded attributes are strings.
#[derive(Clone, Debug, PartialEq)]
pub struct Attr {
    pub name: String,
    pub value: Json,
    /// Ordered metadata (`"primary"`, `"type"`, `"operation"`, ...).
    pub metadata: Vec<(String, Json)>,
}

impl Attr {
    pub fn new(name: impl Into<String>, value: impl Into<Json>) -> Self {
        Self { name: name.into(), value: value.into(), metadata: Vec::new() }
    }

    pub fn meta(&self, key: &str) -> Option<&Json> {
        self.metadata.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn value_str(&self) -> Option<&str> {
        self.value.as_str()
    }
}

/// `Platform::Provisioning::UserData`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UserData {
    attrs: Vec<Attr>,
    /// `SCIMGroupData#replace_all_members?`: a PUT, or a patch `replace` of
    /// `members`, replaces the whole member list.
    pub replace_all_members: bool,
}

impl UserData {
    pub fn new(attrs: Vec<Attr>) -> Self {
        Self { attrs, replace_all_members: false }
    }

    pub fn attrs(&self) -> &[Attr] {
        &self.attrs
    }

    pub fn is_empty(&self) -> bool {
        self.attrs.is_empty()
    }

    /// `append`: adds without replacing.
    pub fn append(&mut self, name: impl Into<String>, value: impl Into<Json>, metadata: Vec<(String, Json)>) {
        self.attrs.push(Attr { name: name.into(), value: value.into(), metadata });
    }

    /// `replace`: deletes the first attribute with the name, then appends.
    pub fn replace(&mut self, name: &str, value: impl Into<Json>) {
        self.delete(name);
        self.append(name, value, Vec::new());
    }

    /// `delete`: the first attribute with the name.
    pub fn delete(&mut self, name: &str) {
        if let Some(i) = self.attrs.iter().position(|a| a.name == name) {
            self.attrs.remove(i);
        }
    }

    pub fn delete_all(&mut self, name: &str) {
        self.attrs.retain(|a| a.name != name);
    }

    pub fn delete_if(&mut self, f: impl Fn(&Attr) -> bool) {
        self.attrs.retain(|a| !f(a));
    }

    pub fn fetch(&self, name: &str) -> Option<&Attr> {
        self.attrs.iter().find(|a| a.name == name)
    }

    pub fn fetch_all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Attr> + 'a {
        self.attrs.iter().filter(move |a| a.name == name)
    }

    pub fn fetch_all_mut<'a>(&'a mut self, name: &'a str) -> impl Iterator<Item = &'a mut Attr> + 'a {
        self.attrs.iter_mut().filter(move |a| a.name == name)
    }

    /// The first value of `name` as a string (`fetch(name, {})["value"]`).
    pub fn value(&self, name: &str) -> Option<&str> {
        self.fetch(name).and_then(Attr::value_str)
    }

    // ------------------------------------------------- default attribute map

    /// `user_name`: `userName`.
    pub fn user_name(&self) -> Option<&str> {
        self.value("userName")
    }

    /// `external_id`: `externalId`.
    pub fn external_id(&self) -> Option<&str> {
        self.value("externalId")
    }

    /// `display_name`: the first of `displayName`, `name.formatted`,
    /// `"%{name.givenName} %{name.familyName}"` (when not blank) and
    /// `userName` (`DEFAULT_ATTRIBUTE_MAPPINGS`, scim_user_data.rb:30-43;
    /// interpolation at attribute_mapped_user_data.rb:223-236).
    pub fn display_name(&self) -> Option<String> {
        for name in ["displayName", "name.formatted"] {
            if let Some(a) = self.fetch(name) {
                if !a.value.is_null() {
                    return Some(a.value.to_ruby_s());
                }
            }
        }
        let given = self.fetch("name.givenName").map(|a| a.value.to_ruby_s()).unwrap_or_default();
        let family = self.fetch("name.familyName").map(|a| a.value.to_ruby_s()).unwrap_or_default();
        let joined = format!("{given} {family}");
        if !joined.trim().is_empty() {
            return Some(joined);
        }
        self.fetch("userName").filter(|a| !a.value.is_null()).map(|a| a.value.to_ruby_s())
    }

    /// `ScimUserData#emails`: every `emails` value, or `[userName]` when there
    /// are none and the user name looks like an email.
    pub fn emails(&self) -> Vec<String> {
        let values: Vec<String> = self.fetch_all("emails").filter_map(|a| a.value_str().map(str::to_owned)).collect();
        if values.is_empty() {
            if let Some(u) = self.user_name().filter(|u| gitvault_users::email::matches_email_regex(u)) {
                return vec![u.to_owned()];
            }
        }
        values
    }

    /// `primary_email`: the first `emails` value with truthy `primary` metadata.
    pub fn primary_email(&self) -> Option<&str> {
        self.fetch_all("emails").find(|a| a.meta("primary").is_some_and(Json::truthy)).and_then(Attr::value_str)
    }

    /// `ScimUserData#email`: the primary email, the first email, or the user
    /// name when it looks like an email.
    pub fn email(&self) -> Option<String> {
        self.primary_email().map(str::to_owned).or_else(|| self.emails().into_iter().next())
    }

    /// `roles`.
    pub fn roles(&self) -> Vec<&Json> {
        self.fetch_all("roles").map(|a| &a.value).collect()
    }

    /// `active?`: the `active` value, case-insensitive `"true"`; missing
    /// counts as active (IdPs do not set it by default).
    pub fn active(&self) -> bool {
        match self.fetch("active") {
            None => true,
            Some(a) => a.value.to_ruby_s().to_lowercase() == "true",
        }
    }

    // ----------------------------------------------------------- SCIM users

    /// `ScimUserData.load` (scim_user_data.rb:61-102) with the default
    /// mapping. `None` when an `emails`, `groups` or `roles` entry is not an
    /// object (the endpoint answers 400 `invalidSyntax`).
    pub fn load_scim_user(input: &Json) -> Option<UserData> {
        let mut attrs = Vec::new();
        // Mapped attributes, in mapping order, each attribute once
        // (`get_mapped_attributes`, scim_user_data.rb:226-246). The
        // interpolated display name entry never matches an input path.
        for name in MAPPED_ATTRIBUTES {
            if attrs.iter().any(|a: &Attr| a.name == *name) {
                continue;
            }
            let mut v = Some(input);
            for part in name.split('.') {
                v = v.and_then(|j| j.get(part));
            }
            if let Some(v) = v.filter(|v| !v.is_null()) {
                attrs.push(Attr::new(*name, v.to_ruby_s()));
            }
        }
        let mut error = false;
        for email in array_of(input.get("emails")) {
            match email.as_object() {
                Some(o) => attrs.push(Attr {
                    name: "emails".into(),
                    value: email.get("value").cloned().unwrap_or(Json::Null),
                    metadata: o.iter().filter(|(k, _)| k != "value").cloned().collect(),
                }),
                None => error = true,
            }
        }
        for group in array_of(input.get("groups")) {
            match group.as_object() {
                Some(_) => attrs.push(Attr::new("groups", group.get("value").cloned().unwrap_or(Json::Null))),
                None => error = true,
            }
        }
        for role in array_of(input.get("roles")) {
            match role.as_object() {
                Some(o) => {
                    if let Some(v) = role.get("value").filter(|v| v.truthy()) {
                        attrs.push(Attr {
                            name: "roles".into(),
                            value: v.clone(),
                            metadata: o.iter().filter(|(k, _)| k != "value").cloned().collect(),
                        });
                    }
                }
                None => error = true,
            }
        }
        (!error).then(|| UserData::new(attrs))
    }

    /// `ScimUserData#as_json` (scim_user_data.rb:186-222): `emails` and
    /// `roles` first (and `groups` unless skipped), then every attribute in
    /// stored order; dotted names become nested objects.
    pub fn scim_as_json(&self, skip_groups: bool) -> Json {
        let mut json = Json::object();
        json.set("emails", Json::Array(Vec::new()));
        json.set("roles", Json::Array(Vec::new()));
        if !skip_groups {
            json.set("groups", Json::Array(Vec::new()));
        }
        for attr in &self.attrs {
            let name = attr.name.as_str();
            if name == "groups" && skip_groups {
                continue;
            }
            if ARRAY_ATTRIBUTES.contains(&name) {
                let mut item = Json::object();
                item.set("value", attr.value.clone());
                for (k, v) in &attr.metadata {
                    item.set(k.clone(), v.clone());
                }
                if let Some(Json::Array(a)) = match &mut json {
                    Json::Object(o) => o.iter_mut().find(|(k, _)| k == name).map(|(_, v)| v),
                    _ => None,
                } {
                    a.push(item);
                } else {
                    json.set(name, Json::Array(vec![item]));
                }
            } else if let Some((outer, inner)) = name.split_once('.') {
                let mut sub = match json.get(outer) {
                    Some(o @ Json::Object(_)) => o.clone(),
                    _ => Json::object(),
                };
                sub.set(inner, attr.value.clone());
                for (k, v) in &attr.metadata {
                    sub.set(k.clone(), v.clone());
                }
                json.set(outer, sub);
            } else {
                json.set(name, attr.value.clone());
            }
        }
        json
    }

    // ---------------------------------------------------------- SCIM groups

    /// `SCIMGroupData.load` (scim_group_data.rb): `userName` and
    /// `displayName` from `displayName`, `externalId` (falling back to
    /// `displayName`), then one `members` entry per member.
    pub fn load_scim_group(input: &Json) -> UserData {
        let display = input.get("displayName").cloned().unwrap_or(Json::Null);
        let external = match input.get("externalId") {
            Some(v) if v.truthy() => v.clone(),
            _ => display.clone(),
        };
        let mut attrs =
            vec![Attr::new("userName", display.clone()), Attr::new("displayName", display), Attr::new("externalId", external)];
        if let Some(Json::Array(members)) = input.get("members") {
            for m in members {
                attrs.push(Attr::new("members", m.get("value").cloned().unwrap_or(Json::Null)));
            }
        }
        UserData::new(attrs)
    }
}

/// The default mapping's single-valued attributes, in mapping order
/// (scim_user_data.rb:30-43): `userName`, `externalId`, the display name
/// candidates, `name.givenName`, `name.familyName`, `active`, `public_keys`,
/// `gpg_keys`, `administrator`.
const MAPPED_ATTRIBUTES: &[&str] = &[
    "userName",
    "externalId",
    "displayName",
    "name.formatted",
    "name.givenName",
    "name.familyName",
    "active",
    "public_keys",
    "gpg_keys",
    "administrator",
];

/// `ARRAY_ATTRIBUTES` (scim_user_data.rb:56).
const ARRAY_ATTRIBUTES: &[&str] = &["groups", "emails", "roles"];

/// Ruby `Array(x)`: nil is empty, an array is itself, anything else is a
/// one-element array (a hash becomes its pairs, which are not objects and so
/// fail the shape check, as legacy's do).
fn array_of(v: Option<&Json>) -> Vec<Json> {
    match v {
        None | Some(Json::Null) => Vec::new(),
        Some(Json::Array(a)) => a.clone(),
        Some(Json::Object(o)) => {
            o.iter().map(|(k, v)| Json::Array(vec![Json::String(k.clone()), v.clone()])).collect()
        }
        Some(other) => vec![other.clone()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body() -> Json {
        Json::parse(
            r#"{
              "schemas": ["urn:ietf:params:scim:schemas:core:2.0:User"],
              "userName": "mona@example.com",
              "name": {"givenName": "Mona", "familyName": "Octocat"},
              "emails": [{"value": "mona@example.com", "type": "work", "primary": true}],
              "active": true,
              "externalId": "a7d0f98382",
              "roles": [{"value": "admin", "primary": false}, {"display": "no value"}]
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn load_and_render_in_legacy_order() {
        let d = UserData::load_scim_user(&body()).unwrap();
        assert_eq!(d.user_name(), Some("mona@example.com"));
        assert_eq!(d.external_id(), Some("a7d0f98382"));
        assert_eq!(d.display_name().as_deref(), Some("Mona Octocat"));
        assert_eq!(d.email().as_deref(), Some("mona@example.com"));
        assert!(d.active());
        let out = serde_json::to_string(&d.scim_as_json(true)).unwrap();
        assert_eq!(
            out,
            r#"{"emails":[{"value":"mona@example.com","type":"work","primary":true}],"roles":[{"value":"admin","primary":false}],"userName":"mona@example.com","externalId":"a7d0f98382","name":{"givenName":"Mona","familyName":"Octocat"},"active":"true"}"#
        );
    }

    #[test]
    fn rejects_non_hash_entries() {
        assert!(UserData::load_scim_user(&Json::parse(r#"{"emails":["a@b.c"]}"#).unwrap()).is_none());
        assert!(UserData::load_scim_user(&Json::parse(r#"{"groups":{"value":"x"}}"#).unwrap()).is_none());
    }

    #[test]
    fn email_falls_back_to_user_name() {
        let d = UserData::load_scim_user(&Json::parse(r#"{"userName":"x@y.io"}"#).unwrap()).unwrap();
        assert_eq!(d.email().as_deref(), Some("x@y.io"));
        let d = UserData::load_scim_user(&Json::parse(r#"{"userName":"x"}"#).unwrap()).unwrap();
        assert_eq!(d.email(), None);
        assert_eq!(d.display_name().as_deref(), Some("x"));
    }

    #[test]
    fn group_load() {
        let g = UserData::load_scim_group(
            &Json::parse(r#"{"displayName":"Eng","members":[{"value":"g1"},{"value":"g2"}]}"#).unwrap(),
        );
        assert_eq!(g.external_id(), Some("Eng"));
        assert_eq!(g.fetch_all("members").count(), 2);
    }
}
