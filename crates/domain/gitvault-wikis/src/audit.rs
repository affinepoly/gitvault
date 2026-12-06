//! `POST /internal/wikis/audits` (`app/api/internal/wikis.rb`).

use crate::ports::AuditRow;

/// `max_wiki_audit_ids_count`
pub const MAX_AUDIT_IDS: usize = 5_000;

pub fn too_many_ids_message() -> String {
    format!("Too many ids, at most {MAX_AUDIT_IDS} ids can be audited in one request.")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditStatus {
    Active,
    Inactive,
    NotFound,
}

impl AuditStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Inactive => "inactive",
            Self::NotFound => "not_found",
        }
    }
}

/// `Set.new(data["repository_ids"])`: unique, first occurrence order.
pub fn unique_ids(ids: &[u64]) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::with_capacity(ids.len());
    for id in ids {
        if !out.contains(id) {
            out.push(*id);
        }
    }
    out
}

/// Results in legacy order: found repositories as the store lists them
/// (`Repository.where(id:)`), then the missing ids in request order.
pub fn audit_results(ids: &[u64], rows: &[AuditRow]) -> Vec<(u64, AuditStatus)> {
    let mut remaining = unique_ids(ids);
    let mut out = Vec::with_capacity(remaining.len());
    for r in rows {
        if !remaining.contains(&r.repository_id) {
            continue;
        }
        let status = match (r.has_wiki, r.active) {
            (false, _) => AuditStatus::NotFound,
            (true, true) => AuditStatus::Active,
            (true, false) => AuditStatus::Inactive,
        };
        out.push((r.repository_id, status));
        remaining.retain(|id| *id != r.repository_id);
    }
    out.extend(remaining.into_iter().map(|id| (id, AuditStatus::NotFound)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_found_then_missing() {
        let rows = [
            AuditRow { repository_id: 2, active: true, has_wiki: true },
            AuditRow { repository_id: 3, active: false, has_wiki: true },
            AuditRow { repository_id: 4, active: true, has_wiki: false },
        ];
        assert_eq!(
            audit_results(&[9, 4, 3, 2, 9], &rows),
            vec![(2, AuditStatus::Active), (3, AuditStatus::Inactive), (4, AuditStatus::NotFound), (9, AuditStatus::NotFound)]
        );
        assert_eq!(too_many_ids_message(), "Too many ids, at most 5000 ids can be audited in one request.");
    }
}
