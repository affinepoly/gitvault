//! Delivery settings (web and email) and the per-reason handler decision.
//!
//! Sources:
//! - `lib/newsies/delivery_options.rb` (`handlers` 26-38 and the per-group
//!   handler functions 47-200).
//! - `lib/newsies/settings.rb` (participating/subscribed handler lists,
//!   vulnerability, continuous integration, custom email toggles).
//! - `packages/notifications/app/models/notifications/settings.rb:627-660`
//!   (the `Settings` struct: watcher, participant, actions, vulnerability,
//!   and the custom email fields).

use crate::reason::Reason;

/// One web/email channel pair (`WatcherSettings`, `ParticipantSettings`, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Channels {
    pub email: bool,
    pub web: bool,
}

/// Actions (CI) settings; `failures` means "only failed workflows".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ActionsChannels {
    pub email: bool,
    pub web: bool,
    pub failures: bool,
}

/// A user's routing settings (`Notifications::Settings::Settings`). `None`
/// groups behave as all-off (`settings.watcher&.email`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliverySettings {
    pub watcher: Option<Channels>,
    pub participant: Option<Channels>,
    pub vulnerability: Option<Channels>,
    pub actions: Option<ActionsChannels>,
    /// Custom email toggles ("Customize email updates").
    pub issue_comment_email: bool,
    pub pull_request_review_email: bool,
    pub pull_request_push_email: bool,
    /// `notify_own_via_email`.
    pub own_email: bool,
}

impl Default for DeliverySettings {
    /// Newsies defaults: email for participating and watching, web off, custom
    /// email toggles on. (Web defaults depend on account age in legacy,
    /// service.rb:970-988; callers decide.)
    fn default() -> Self {
        let email_only = Some(Channels { email: true, web: false });
        DeliverySettings {
            watcher: email_only,
            participant: email_only,
            vulnerability: email_only,
            actions: Some(ActionsChannels { email: true, web: false, failures: false }),
            issue_comment_email: true,
            pull_request_review_email: true,
            pull_request_push_email: true,
            own_email: false,
        }
    }
}

impl DeliverySettings {
    /// `Notifications::Settings.web?` (settings.rb:594-604).
    pub fn any_web(&self) -> bool {
        self.watcher.is_some_and(|c| c.web)
            || self.participant.is_some_and(|c| c.web)
            || self.vulnerability.is_some_and(|c| c.web)
            || self.actions.is_some_and(|c| c.web)
    }
}

/// Delivery channel (`Newsies::HANDLER_EMAIL`, `HANDLER_WEB`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Handler {
    Email,
    Web,
}

/// Kind of the delivered comment, for the custom email toggles
/// (`exclude_email?`) and the vulnerability web-only case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentKind {
    IssueComment,
    PullRequestReview,
    PullRequestReviewComment,
    PullRequestPushNotification,
    /// `RepositoryVulnerabilityAlert::WebNotification`.
    VulnerabilityWebNotification,
    Other,
}

/// What `DeliveryOptions` reads about the delivery and the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeliveryContext {
    /// `delivery.thread_type == "Issue"` (issues and PRs both use "Issue").
    pub thread_is_issue: bool,
    pub thread_is_gist: bool,
    pub comment: CommentKind,
    /// The user watches the repository (`repository_subscribed?`); false when
    /// the list is not a repository.
    pub subscribed_to_list: bool,
    /// Enterprise server. CI and approval notifications are only delivered by
    /// newsies there; on dotcom notifyd delivers them.
    pub enterprise: bool,
    /// Web for issues/PRs (and gists) is delivered by notifyd on dotcom
    /// (`maybe_exclude_web_for_issues`, `maybe_exclude_web_for_gists`). Set
    /// to false to model a single delivery pipeline, which is what the
    /// rewrite has.
    pub web_handled_elsewhere: bool,
    /// For CI: whether the check suite should be delivered under the user's
    /// "failures only" setting (`comment.deliver?(settings.actions)`).
    pub ci_result_deliverable: bool,
}

impl Default for DeliveryContext {
    fn default() -> Self {
        DeliveryContext {
            thread_is_issue: false,
            thread_is_gist: false,
            comment: CommentKind::Other,
            subscribed_to_list: false,
            enterprise: true,
            web_handled_elsewhere: false,
            ci_result_deliverable: true,
        }
    }
}

/// `DeliveryOptions#handlers`: which channels deliver a notification with
/// this reason. `reason` is `None` when it does not normalize; that falls
/// through to the watcher (subscribed) settings, as in legacy.
pub fn handlers(reason: Option<Reason>, s: &DeliverySettings, ctx: &DeliveryContext) -> Vec<Handler> {
    let on = |c: Option<Channels>, f: fn(Channels) -> bool| c.is_some_and(f);
    let email = |c: Channels| c.email;
    let web = |c: Channels| c.web;
    let mut out = Vec::new();
    match reason {
        Some(r) if r.is_participating() => {
            if ctx.subscribed_to_list {
                if on(s.participant, email) || on(s.watcher, email) {
                    out.push(Handler::Email);
                }
                if on(s.participant, web) || on(s.watcher, web) {
                    out.push(Handler::Web);
                }
            } else {
                if on(s.participant, email) {
                    out.push(Handler::Email);
                }
                if on(s.participant, web) {
                    out.push(Handler::Web);
                }
            }
            exclude_web_for_issues(&mut out, ctx);
            if ctx.thread_is_gist && ctx.web_handled_elsewhere {
                out.retain(|h| *h != Handler::Web);
            }
            exclude_email(&mut out, s, ctx);
        }
        Some(Reason::SecurityAlert) => {
            if ctx.thread_is_issue && ctx.subscribed_to_list {
                if on(s.vulnerability, email) || on(s.watcher, email) {
                    out.push(Handler::Email);
                }
                if on(s.vulnerability, web) || on(s.watcher, web) {
                    out.push(Handler::Web);
                }
            } else if ctx.comment == CommentKind::VulnerabilityWebNotification {
                if on(s.vulnerability, web) {
                    out.push(Handler::Web);
                }
            } else {
                if on(s.vulnerability, email) {
                    out.push(Handler::Email);
                }
                if on(s.vulnerability, web) {
                    out.push(Handler::Web);
                }
            }
        }
        Some(Reason::CiActivity) | Some(Reason::ApprovalRequested) => {
            if !ctx.enterprise {
                return out;
            }
            if reason == Some(Reason::CiActivity) && !ctx.ci_result_deliverable {
                return out;
            }
            if s.actions.is_some_and(|a| a.email) {
                out.push(Handler::Email);
            }
            if s.actions.is_some_and(|a| a.web) {
                out.push(Handler::Web);
            }
        }
        _ => {
            if on(s.watcher, email) {
                out.push(Handler::Email);
            }
            if on(s.watcher, web) {
                out.push(Handler::Web);
            }
            exclude_web_for_issues(&mut out, ctx);
            exclude_email(&mut out, s, ctx);
        }
    }
    out
}

fn exclude_web_for_issues(out: &mut Vec<Handler>, ctx: &DeliveryContext) {
    if ctx.thread_is_issue && ctx.web_handled_elsewhere && !ctx.enterprise {
        out.retain(|h| *h != Handler::Web);
    }
}

/// `DeliveryOptions#exclude_email?`.
fn exclude_email(out: &mut Vec<Handler>, s: &DeliverySettings, ctx: &DeliveryContext) {
    let exclude = match ctx.comment {
        CommentKind::IssueComment => !s.issue_comment_email,
        CommentKind::PullRequestPushNotification => !s.pull_request_push_email,
        CommentKind::PullRequestReview | CommentKind::PullRequestReviewComment => !s.pull_request_review_email,
        _ => false,
    };
    if exclude {
        out.retain(|h| *h != Handler::Email);
    }
}

/// Convenience: should this channel deliver?
pub fn should_deliver(handler: Handler, reason: Option<Reason>, s: &DeliverySettings, ctx: &DeliveryContext) -> bool {
    handlers(reason, s, ctx).contains(&handler)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(watcher: (bool, bool), participant: (bool, bool)) -> DeliverySettings {
        DeliverySettings {
            watcher: Some(Channels { email: watcher.0, web: watcher.1 }),
            participant: Some(Channels { email: participant.0, web: participant.1 }),
            ..DeliverySettings::default()
        }
    }

    #[test]
    fn participating_uses_participant_unless_watching() {
        let s = settings((false, true), (true, false));
        let ctx = DeliveryContext::default();
        assert_eq!(handlers(Some(Reason::Mention), &s, &ctx), vec![Handler::Email]);
        let watching = DeliveryContext { subscribed_to_list: true, ..ctx };
        assert_eq!(handlers(Some(Reason::Mention), &s, &watching), vec![Handler::Email, Handler::Web]);
        assert_eq!(handlers(Some(Reason::Subscribed), &s, &ctx), vec![Handler::Web]);
        assert_eq!(handlers(None, &s, &ctx), vec![Handler::Web]);
    }

    #[test]
    fn custom_email_toggles() {
        let mut s = settings((true, true), (true, true));
        s.issue_comment_email = false;
        let ctx = DeliveryContext { comment: CommentKind::IssueComment, ..Default::default() };
        assert_eq!(handlers(Some(Reason::Comment), &s, &ctx), vec![Handler::Web]);
        let ctx = DeliveryContext { comment: CommentKind::PullRequestReview, ..Default::default() };
        assert_eq!(handlers(Some(Reason::Comment), &s, &ctx), vec![Handler::Email, Handler::Web]);
    }

    #[test]
    fn vulnerability_and_ci() {
        let mut s = settings((false, true), (false, false));
        s.vulnerability = Some(Channels { email: true, web: false });
        let ctx = DeliveryContext { thread_is_issue: true, subscribed_to_list: true, ..Default::default() };
        assert_eq!(handlers(Some(Reason::SecurityAlert), &s, &ctx), vec![Handler::Email, Handler::Web]);
        let ctx = DeliveryContext { comment: CommentKind::VulnerabilityWebNotification, ..Default::default() };
        assert!(handlers(Some(Reason::SecurityAlert), &s, &ctx).is_empty());
        s.actions = Some(ActionsChannels { email: false, web: true, failures: true });
        let ctx = DeliveryContext { ci_result_deliverable: false, ..Default::default() };
        assert!(handlers(Some(Reason::CiActivity), &s, &ctx).is_empty());
        assert_eq!(handlers(Some(Reason::ApprovalRequested), &s, &ctx), vec![Handler::Web]);
        let dotcom = DeliveryContext { enterprise: false, ..Default::default() };
        assert!(handlers(Some(Reason::ApprovalRequested), &s, &dotcom).is_empty());
    }

    #[test]
    fn web_excluded_when_notifyd_handles_it() {
        let s = settings((true, true), (true, true));
        let ctx = DeliveryContext { thread_is_issue: true, enterprise: false, web_handled_elsewhere: true, ..Default::default() };
        assert!(should_deliver(Handler::Email, Some(Reason::Author), &s, &ctx));
        assert!(!should_deliver(Handler::Web, Some(Reason::Author), &s, &ctx));
        assert!(s.any_web());
    }
}
