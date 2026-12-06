//! Reading timelines (`Stratocaster::Timeline.for` and its subclasses).

use std::collections::HashSet;

use crate::event::Event;
use crate::filters::{self, Filter, Viewer};
use crate::ports::{EventStore, FilterFacts};
use crate::timeline::{Strategy, TimelineKey};
use crate::{ActivityError, EventId, DEFAULT_INDEX_SIZE, DEFAULT_PAGE_SIZE};

/// `OrgAllTimeline` batching (`org_all_timeline.rb:20-23`): batches of
/// `page_size * 1.5` ids, at most three.
const ORG_ALL_BATCH: usize = DEFAULT_PAGE_SIZE * 3 / 2;
const ORG_ALL_MAX_BATCHES: usize = 3;

async fn load<S: EventStore, F: FilterFacts>(
    store: &S,
    facts: &F,
    viewer: &Viewer,
    ids: &[EventId],
    chain: &[Filter],
) -> Result<(Vec<Event>, Vec<EventId>), ActivityError> {
    let events = store.get_all(ids).await?;
    let ctx = facts.context(viewer, &events).await?;
    let all: Vec<EventId> = events.iter().map(|e| e.id).collect();
    let kept = filters::apply(events, chain, viewer, &ctx);
    let kept_ids: HashSet<EventId> = kept.iter().map(|e| e.id).collect();
    let discarded = all.into_iter().filter(|id| !kept_ids.contains(id)).collect();
    Ok((kept, discarded))
}

/// `(ids_a + ids_b).uniq.sort.reverse.first(DEFAULT_INDEX_SIZE)`
/// (`homepage_all_timeline.rb:13-14`, `user_received_events_timeline.rb:21-25`).
fn merge_ids(mut a: Vec<EventId>, b: Vec<EventId>) -> Vec<EventId> {
    a.extend(b);
    a.sort_unstable_by(|x, y| y.cmp(x));
    a.dedup();
    a.truncate(DEFAULT_INDEX_SIZE);
    a
}

/// The visible events of a timeline before pagination.
pub async fn visible_events<S: EventStore, F: FilterFacts>(
    store: &S,
    facts: &F,
    key: &TimelineKey,
    viewer: &Viewer,
) -> Result<Vec<Event>, ActivityError> {
    match (key.strategy(), key) {
        (Strategy::ReceivedEvents, TimelineKey::UserReceivedEvents(u)) | (Strategy::HomepageAll, TimelineKey::User(u)) => {
            let all = store.ids(&TimelineKey::User(*u)).await?;
            let public = store.ids(&TimelineKey::UserPublic(*u)).await?;
            let ids = merge_ids(all, public);
            Ok(load(store, facts, viewer, &ids, &filters::basic(viewer)).await?.0)
        }
        (Strategy::OrgAll, TimelineKey::OrgAll(org)) => org_all(store, facts, key, &TimelineKey::OrgPublic(*org), viewer).await,
        _ => {
            let ids = store.ids(key).await?;
            Ok(load(store, facts, viewer, &ids, &filters::rest(viewer)).await?.0)
        }
    }
}

/// `OrgAllTimeline#visible_events` (`org_all_timeline.rb:17-80`): up to
/// three batches of the org dashboard, filtered by team membership at
/// dispatch time; when that yields less than a page and at least as many
/// were discarded as kept, public organization events fill in.
async fn org_all<S: EventStore, F: FilterFacts>(
    store: &S,
    facts: &F,
    key: &TimelineKey,
    public_key: &TimelineKey,
    viewer: &Viewer,
) -> Result<Vec<Event>, ActivityError> {
    let org_all_ids = store.ids(key).await?;
    let chain = filters::org_all(viewer);
    let mut events = Vec::new();
    let mut discarded = Vec::new();
    let mut visited: HashSet<EventId> = HashSet::new();
    let mut index = 0;
    let mut slice_len: Option<usize> = None;
    while events.len() < DEFAULT_PAGE_SIZE
        && slice_len.is_none_or(|n| n == ORG_ALL_BATCH)
        && index < ORG_ALL_MAX_BATCHES
    {
        let start = index * ORG_ALL_BATCH;
        let slice: Vec<EventId> = org_all_ids.iter().skip(start).take(ORG_ALL_BATCH).copied().collect();
        slice_len = Some(slice.len());
        if !slice.is_empty() {
            let (kept, dropped) = load(store, facts, viewer, &slice, &chain).await?;
            events.extend(kept);
            discarded.extend(dropped);
            visited.extend(slice);
        } else {
            // `slice.empty?` keeps the loop going in legacy; an empty slice
            // past the end stays empty, so stop here.
            break;
        }
        index += 1;
    }

    if events.len() < DEFAULT_PAGE_SIZE && discarded.len() >= events.len() {
        let rest: Vec<EventId> =
            store.ids(public_key).await?.into_iter().filter(|id| !visited.contains(id)).collect();
        if !rest.is_empty() {
            let (kept, _) = load(store, facts, viewer, &rest, &filters::org_public_fallback(viewer)).await?;
            events.extend(kept);
            events.sort_by_key(|e| std::cmp::Reverse(e.id));
        }
    }
    Ok(events)
}

/// `paginate(page:, per_page:)` on the visible events (`timeline.rb:95-97`).
pub fn page(events: &[Event], page: u64, per_page: u64) -> &[Event] {
    let start = (page.saturating_sub(1)).saturating_mul(per_page) as usize;
    let end = start.saturating_add(per_page as usize).min(events.len());
    if start >= events.len() {
        &[]
    } else {
        &events[start..end]
    }
}

/// `pagination_limit_exceeded?` (`app/api/events.rb:562-564`).
pub fn pagination_limit_exceeded(page: u64, per_page: u64) -> bool {
    page.saturating_mul(per_page) > crate::MAX_EVENTS
}

/// The ETag pre-image of `Timeline.fingerprint` (`timeline.rb:134-137`):
/// the key followed directly by the ids joined with `:`. The API hashes it
/// with SHA-256.
pub fn fingerprint_input(key: &TimelineKey, events: &[Event]) -> String {
    let ids: Vec<String> = events.iter().map(|e| e.id.0.to_string()).collect();
    format!("{key}{}", ids.join(":"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_and_cap() {
        let a: Vec<EventId> = (1..=200).map(EventId).collect();
        let b: Vec<EventId> = (150..=400).map(EventId).collect();
        let m = merge_ids(a, b);
        assert_eq!(m.len(), 300);
        assert_eq!(m[0], EventId(400));
        assert_eq!(m[299], EventId(101));
    }

    #[test]
    fn limits() {
        assert!(!pagination_limit_exceeded(10, 30));
        assert!(pagination_limit_exceeded(11, 30));
        assert!(pagination_limit_exceeded(4, 100));
        assert!(!pagination_limit_exceeded(3, 100));
    }
}
