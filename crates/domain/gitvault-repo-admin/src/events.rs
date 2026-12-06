//! Domain events legacy sends after commit (webhooks, audit log, mail).
//! Delivery belongs to the outbox (fundamental 08); this crate only names
//! what happened.

use gitvault_core::RepoId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AdminEvent {
    /// `deploy_key` created (public_key.rb:122 `notify_creation`, mail).
    DeployKeyCreated { repo: RepoId, key_id: u64 },
    /// `DeployKeyDeletedWebhookJob` (public_key.rb:625).
    DeployKeyDeleted { repo: RepoId, key_id: u64, actor_id: Option<u64> },
    /// `key_link.create` (key_link.rb:138).
    AutolinkCreated { repo: RepoId, autolink_id: u64 },
    /// `AutolinkEvent` `deleted` (key_link.rb:167).
    AutolinkDeleted { repo: RepoId, autolink_id: u64 },
    /// `instrument_topic_updates` (repository_topic.rb:214).
    TopicsReplaced { repo: RepoId, actor_id: u64 },
    /// `RepositoryCollabInvitationJob` (repository_invitation.rb:154).
    InvitationCreated { repo: RepoId, invitation_id: u64 },
    /// `instrument_acceptance` (repository_invitation.rb:533).
    InvitationAccepted { repo: RepoId, invitation_id: u64, user_id: u64 },
    /// `instrument_rejection` (repository_invitation.rb:555).
    InvitationDeclined { repo: RepoId, invitation_id: u64, user_id: u64 },
    /// Rescinded by an administrator (`invitation.destroy`).
    InvitationDeleted { repo: RepoId, invitation_id: u64 },
    /// `star` webhook / `Stars.domain.star_repository`.
    Starred { repo: RepoId, user_id: u64 },
    Unstarred { repo: RepoId, user_id: u64 },
    /// `fork` webhook, after the fork orchestration.
    Forked { parent: RepoId, fork: RepoId },
}

/// Receives domain events.
pub trait AdminEvents: Send + Sync {
    fn emit(&self, event: AdminEvent);
}
