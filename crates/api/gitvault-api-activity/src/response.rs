//! The event body (`stratocaster_event_hash`,
//! `app/api/serializer/events_dependency.rb:5-33`) and HTTP dates.

use gitvault_activity::event::Event;
use gitvault_activity::json::{Json, Obj};
use gitvault_api::shared::time::{civil_from_days, xmlschema};
use sha2::{Digest, Sha256};

/// `event_avatar_url` (`app/api/serializer/avatars_dependency.rb:12-14`).
fn avatar_url(avatars_base: &str, id: u64) -> String {
    format!("{avatars_base}/u/{id}?")
}

/// One event. Key order follows the legacy hash: the `sender` hash
/// (`id`, `login`, `display_login`, `gravatar_id`) gains `url` and
/// `avatar_url`; `repo` keeps `id` and gets `name` (`owner/name`) and `url`;
/// `org` is appended last when present.
pub fn event_hash(api_base: &str, avatars_base: &str, e: &Event) -> Json {
    let actor = Obj::new()
        .set("id", &e.actor.id.0)
        .set("login", &e.actor.login)
        .set("display_login", &e.actor.display_login)
        .set("gravatar_id", "")
        .set("url", &format!("{api_base}/users/{}", e.actor.login))
        .set("avatar_url", &avatar_url(avatars_base, e.actor.id.0))
        .build();
    // `repo[:name] = ...` after `repo.delete("name")` puts name after id;
    // `source_id` is deleted; url comes last.
    let repo = match &e.repo {
        Some(r) => {
            let name = format!("{}/{}", r.owner_login, r.name);
            Obj::new().set("id", &r.id.get()).set("name", &name).set("url", &format!("{api_base}/repos/{name}")).build()
        }
        None => Json::null(),
    };
    let mut o = Obj::new()
        .set("id", &e.id.0.to_string())
        .set("type", e.event_type.as_str())
        .raw("actor", actor)
        .raw("repo", repo)
        .raw("payload", e.payload.to_json())
        .set("public", &e.is_public())
        .set("created_at", &xmlschema(e.created_at.0));
    if let Some(org) = &e.org {
        o = o.raw(
            "org",
            Obj::new()
                .set("id", &org.id.0)
                .set("login", &org.login)
                .set("gravatar_id", "")
                .set("url", &format!("{api_base}/orgs/{}", org.login))
                .set("avatar_url", &avatar_url(avatars_base, org.id.0))
                .build(),
        );
    }
    o.build()
}

pub fn sha256_hex(s: &str) -> String {
    Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// `Time#httpdate`: `Tue, 14 Nov 2023 22:13:20 GMT`.
pub fn http_date(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{}, {d:02} {} {y:04} {:02}:{:02}:{:02} GMT",
        DAYS[days.rem_euclid(7) as usize],
        MONTHS[(m - 1) as usize],
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// `Time.httpdate` for Sinatra's `If-Modified-Since` check; `None` where
/// Ruby raises (the header is then ignored).
pub fn parse_http_date(s: &str) -> Option<i64> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    let [_, d, mon, y, t, "GMT"] = parts.as_slice() else { return None };
    let d: i64 = d.parse().ok()?;
    let m = MONTHS.iter().position(|x| x == mon)? as i64 + 1;
    let y: i64 = y.parse().ok()?;
    let hms: Vec<i64> = t.split(':').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [h, mi, se] = hms.as_slice() else { return None };
    if !(1..=31).contains(&d) || *h > 23 || *mi > 59 || *se > 60 {
        return None;
    }
    // days_from_civil
    let yy = if m <= 2 { y - 1 } else { y };
    let era = yy.div_euclid(400);
    let yoe = yy - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + se)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_dates_round_trip() {
        let s = http_date(1_700_000_000);
        assert_eq!(s, "Tue, 14 Nov 2023 22:13:20 GMT");
        assert_eq!(parse_http_date(&s), Some(1_700_000_000));
        assert_eq!(parse_http_date("yesterday"), None);
    }
}
