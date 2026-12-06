//! The outbox consumer: ref updates, issue events and comments become
//! activity events (fundamental 08).
//!
//! Legacy paths:
//! * a push's ref updates are kept when `before != after` and the ref is a
//!   branch or tag (`packages/repositories/app/public/repositories/push_hydro_message_job.rb:88-104`);
//!   a created ref queues `CreateEvent` and a deleted ref `DeleteEvent`
//!   (`app/jobs/hydro_stratocaster_on_push_job.rb:9-18`); any other update
//!   queues `PushEvent`
//!   (`packages/stratocaster/app/jobs/hydro_stratocaster_repository_ref_update_recorded_job.rb:10-20`);
//! * issue and pull request actions build `IssuesEvent` / `PullRequestEvent`
//!   and fan out only `DISPATCHABLE_ACTIONS` (`attributes/issues.rb`,
//!   `attributes/pull_request.rb`, `issues/action_metadata.rb:367-371`);
//! * a new issue comment builds `IssueCommentEvent` (`attributes/issue_comment.rb`).
//!
//! `ProcessEventJob` builds the event and `UpdateEventFeedsJob` fans it out;
//! here both happen in one [`EventStore::insert`], keyed by the outbox row, so
//! redelivery is a no-op.
//!
//! Differences, by design: `created_at` is the envelope's `occurred_at`
//! (legacy: when the job ran), so a late or repeated delivery keeps the
//! original time; a push's `push_id` is the outbox event id, since there is
//! no `pushes` row.

use std::future::Future;

use gitvault_core::outbox::{HandlerError, IssueAction, OutboxEnvelope, OutboxHandler, OutboxPayload, OutboxRecord};

use crate::event::{parse_ref, ActorRef, EventType, NewEvent, OrgRef, PusherType, RefType, RepoRef};
use crate::payload::{dispatchable_action, Payload, PushCommit, COMMITS_LOADED, COMMITS_SUMMARY_LIMIT};
use crate::ports::{ActivityDirectory, EventStore, RepoFacts, SourceKey, UserFacts};
use crate::timeline::fanout_keys;
use crate::{ActivityError, EventId, OrgId, UnixTime, UserId};

/// What one record produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Stored(EventId),
    /// Nothing to record: not a branch or tag, an action that is not
    /// dispatched, or the repository, actor or subject is gone.
    Skipped,
}

/// The consumer. `api_base` is the API root for commit URLs in push
/// payloads (`GitVault.api_url`).
pub struct ActivityHandler<S, D> {
    pub store: S,
    pub directory: D,
    pub api_base: String,
}

fn issue_action(a: IssueAction) -> &'static str {
    match a {
        IssueAction::Opened => "opened",
        IssueAction::Edited => "edited",
        IssueAction::Closed => "closed",
        IssueAction::Reopened => "reopened",
    }
}

fn actor_ref(u: &UserFacts) -> ActorRef {
    ActorRef { id: u.id, login: u.login.clone(), display_login: u.display_login.clone() }
}

/// `branch_or_tag?` (`commits_helper.rb`): `\Arefs/(?:heads|tags)/`.
fn branch_or_tag(r: &str) -> bool {
    r.starts_with("refs/heads/") || r.starts_with("refs/tags/")
}

impl<S: EventStore, D: ActivityDirectory> ActivityHandler<S, D> {
    pub async fn handle(&self, record: &OutboxRecord) -> Result<Outcome, ActivityError> {
        let env = &record.envelope;
        let Some(repo) = self.directory.repository(env.repo).await? else {
            return Ok(Outcome::Skipped);
        };
        let built = match &env.payload {
            OutboxPayload::RefUpdated { ref_name, before, after, .. } => {
                self.ref_event(env, &repo, record.id.0, ref_name.as_str(), before.as_str(), after.as_str(), before.is_zero(), after.is_zero())
                    .await?
            }
            OutboxPayload::IssueEvent { issue_id, pull_request, action, .. } => {
                self.issue_event(env, *issue_id, *pull_request, issue_action(*action)).await?
            }
            OutboxPayload::CommentCreated { comment_id, issue_id, .. } => {
                self.comment_event(env, *issue_id, *comment_id).await?
            }
            // No activity event for these (labels, merges and repository
            // changes reach the feed through other events).
            OutboxPayload::IssueChanged { .. } | OutboxPayload::RepositoryChanged => None,
        };
        let Some((event_type, actor, payload)) = built else {
            return Ok(Outcome::Skipped);
        };
        let event = self.event(env, &repo, event_type, actor, payload).await?;
        let targets = self.targets(&repo).await?;
        let keys = fanout_keys(&event, &targets);
        let id = self.store.insert(SourceKey { outbox_id: record.id.0, index: 0 }, event, keys).await?;
        Ok(Outcome::Stored(id))
    }

    #[allow(clippy::too_many_arguments)]
    async fn ref_event(
        &self,
        env: &OutboxEnvelope,
        repo: &RepoFacts,
        outbox_id: u64,
        full_ref: &str,
        before: &str,
        after: &str,
        created: bool,
        deleted: bool,
    ) -> Result<Option<(EventType, ActorRef, Payload)>, ActivityError> {
        if before == after || !branch_or_tag(full_ref) {
            return Ok(None);
        }
        let pusher = match env.actor {
            Some(id) => self.directory.user(UserId(id)).await?,
            None => None,
        };
        if created || deleted {
            // `set_actor_from_pusher` (`attributes.rb:85-92`).
            let (actor, pusher_type) = match pusher {
                Some(u) => (u, PusherType::User),
                None => {
                    let fallback = repo.created_by.unwrap_or(repo.owner_id);
                    let user = match self.directory.user(fallback).await? {
                        Some(u) => u,
                        None if fallback != repo.owner_id => match self.directory.user(repo.owner_id).await? {
                            Some(u) => u,
                            None => return Ok(None),
                        },
                        None => return Ok(None),
                    };
                    (user, PusherType::DeployKey)
                }
            };
            let ref_type = RefType::from_ref(Some(full_ref), RefType::Unknown);
            let short_ref = Some(parse_ref(full_ref));
            let (t, payload) = if created {
                (
                    EventType::Create,
                    Payload::Create {
                        short_ref,
                        ref_type,
                        master_branch: repo.default_branch.clone(),
                        description: repo.description.clone(),
                        pusher_type,
                    },
                )
            } else {
                (EventType::Delete, Payload::Delete { short_ref, ref_type, pusher_type })
            };
            return Ok(Some((t, actor_ref(&actor), payload)));
        }
        // `Attributes::Push#from` returns without an actor (`push.rb:235`).
        let Some(actor) = pusher else { return Ok(None) };
        let pushed = self.directory.push_commits(repo.id, before, after).await?;
        let skip = pushed.commits.len().saturating_sub(COMMITS_LOADED);
        let nwo = format!("{}/{}", repo.owner_login, repo.name);
        let commits = pushed.commits[skip..]
            .iter()
            .take(COMMITS_SUMMARY_LIMIT)
            .map(|c| PushCommit {
                sha: c.sha.clone(),
                author_email: c.author_email.clone(),
                author_name: c.author_name.clone(),
                message: c.message.clone(),
                distinct: c.distinct,
                url: format!("{}/repos/{nwo}/commits/{}", self.api_base, c.sha),
            })
            .collect();
        Ok(Some((
            EventType::Push,
            actor_ref(&actor),
            Payload::Push {
                repository_id: repo.id.get(),
                push_id: outbox_id,
                size: pushed.total,
                distinct_size: pushed.distinct,
                full_ref: full_ref.to_owned(),
                head: after.to_owned(),
                before: before.to_owned(),
                commits,
            },
        )))
    }

    /// The acting user, or `fallback` (the issue's author) without one
    /// (`actor_id ? User.find_by_id(actor_id) : @issue.user`).
    async fn actor_or(&self, env: &OutboxEnvelope, fallback: UserId) -> Result<Option<UserFacts>, ActivityError> {
        self.directory.user(env.actor.map_or(fallback, UserId)).await
    }

    async fn issue_event(
        &self,
        env: &OutboxEnvelope,
        issue_id: u64,
        pull_request: bool,
        action: &str,
    ) -> Result<Option<(EventType, ActorRef, Payload)>, ActivityError> {
        if !dispatchable_action(action) {
            return Ok(None);
        }
        let Some(issue) = self.directory.issue(issue_id).await? else { return Ok(None) };
        let Some(actor) = self.actor_or(env, issue.author).await? else { return Ok(None) };
        if pull_request {
            let Some(pull) = self.directory.pull_request(issue_id).await? else { return Ok(None) };
            return Ok(Some((
                EventType::PullRequest,
                actor_ref(&actor),
                Payload::PullRequest { action: action.into(), number: pull.number, pull_request: pull.json, meta: vec![] },
            )));
        }
        Ok(Some((
            EventType::Issues,
            actor_ref(&actor),
            Payload::Issues { action: action.into(), issue: issue.json, meta: vec![] },
        )))
    }

    async fn comment_event(
        &self,
        env: &OutboxEnvelope,
        issue_id: u64,
        comment_id: u64,
    ) -> Result<Option<(EventType, ActorRef, Payload)>, ActivityError> {
        let Some(comment) = self.directory.comment(comment_id).await? else { return Ok(None) };
        let Some(issue) = self.directory.issue(issue_id).await? else { return Ok(None) };
        // The sender is the comment's author, who is the envelope's actor.
        let Some(actor) = (match env.actor {
            Some(a) => self.directory.user(UserId(a)).await?,
            None => None,
        }) else {
            return Ok(None);
        };
        Ok(Some((EventType::IssueComment, actor_ref(&actor), Payload::IssueComment { issue: issue.json, comment })))
    }

    async fn event(
        &self,
        env: &OutboxEnvelope,
        repo: &RepoFacts,
        event_type: EventType,
        actor: ActorRef,
        payload: Payload,
    ) -> Result<NewEvent, ActivityError> {
        let org = repo.owner_is_org.then(|| OrgRef { id: OrgId(repo.owner_id.0), login: repo.owner_login.clone() });
        // `TeamMembersFilter.team_members_for`, the repository branch without
        // a team (`team_members_filter.rb:891-907`): organization members,
        // narrowed to readers of a private repository.
        let team_members = if org.is_some() {
            let members = self.directory.org_members(repo.owner_id).await?;
            if repo.public {
                members
            } else {
                self.directory.readers(repo.id, members).await?
            }
        } else {
            Vec::new()
        };
        Ok(NewEvent {
            event_type,
            actor,
            repo: Some(RepoRef {
                id: repo.id,
                name: repo.name.clone(),
                owner_login: repo.owner_login.clone(),
                network_id: repo.network_id,
            }),
            org,
            public: repo.public,
            created_at: UnixTime((env.occurred_at.0 / 1000) as i64),
            payload,
            team_members,
        })
    }

    /// `targets_for(repo)` / `targets_for(issue)` (`attributes.rb:129-163`):
    /// the repository's subscribers, narrowed to readers when private.
    async fn targets(&self, repo: &RepoFacts) -> Result<Vec<UserId>, ActivityError> {
        let subscribers = self.directory.subscribers(repo.id).await?;
        if repo.public || subscribers.is_empty() {
            Ok(subscribers)
        } else {
            self.directory.readers(repo.id, subscribers).await
        }
    }
}

/// Plugs the consumer into the relay. Port failures are retryable.
#[allow(clippy::manual_async_fn)] // explicit `Send` future, as the trait requires
impl<S, D> OutboxHandler for ActivityHandler<S, D>
where
    S: EventStore + Sync,
    D: ActivityDirectory + Sync,
{
    fn name(&self) -> &'static str {
        "activity"
    }

    fn handle<'a>(&'a self, record: &'a OutboxRecord) -> impl Future<Output = Result<(), HandlerError>> + Send + 'a {
        async move {
            match ActivityHandler::handle(self, record).await {
                Ok(_) => Ok(()),
                Err(ActivityError::Unavailable(e)) => Err(HandlerError::Retryable(e)),
            }
        }
    }
}
