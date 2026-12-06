//! Subscription and notification reasons.
//!
//! Sources:
//! - `lib/newsies/reasons.rb` (`LowPriority`, `Participating`,
//!   `valid_reason_from`).
//! - `packages/notifications/app/jobs/hydro_notifyd_deliver_web_job.rb:45-87`
//!   (`ReasonsConverter`: notifyd-to-newsies mapping and precedence).
//! - `packages/notifications/app/models/newsies/notification_entry.rb:50-84`
//!   (`PARTICIPATING_REASONS`, `FOCUS_REASONS`, `CLIENT_APPS_IMPORTANT_REASONS`).
//! - `app/platform/enums/notification_reason.rb` (the public reason values).

/// A normalized reason, as stored on subscriptions and notification entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Reason {
    Assign,
    Author,
    Comment,
    Mention,
    TeamMention,
    ReviewRequested,
    StateChange,
    Manual,
    CiActivity,
    SecurityAlert,
    SecurityAdvisoryCredit,
    ApprovalRequested,
    Push,
    ReadyForReview,
    Subscribed,
    Invitation,
    YourActivity,
    Saved,
    MemberFeatureRequested,
    AgentSessionFinished,
}

impl Reason {
    pub const ALL: [Reason; 20] = [
        Reason::Assign,
        Reason::Author,
        Reason::Comment,
        Reason::Mention,
        Reason::TeamMention,
        Reason::ReviewRequested,
        Reason::StateChange,
        Reason::Manual,
        Reason::CiActivity,
        Reason::SecurityAlert,
        Reason::SecurityAdvisoryCredit,
        Reason::ApprovalRequested,
        Reason::Push,
        Reason::ReadyForReview,
        Reason::Subscribed,
        Reason::Invitation,
        Reason::YourActivity,
        Reason::Saved,
        Reason::MemberFeatureRequested,
        Reason::AgentSessionFinished,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Assign => "assign",
            Reason::Author => "author",
            Reason::Comment => "comment",
            Reason::Mention => "mention",
            Reason::TeamMention => "team_mention",
            Reason::ReviewRequested => "review_requested",
            Reason::StateChange => "state_change",
            Reason::Manual => "manual",
            Reason::CiActivity => "ci_activity",
            Reason::SecurityAlert => "security_alert",
            Reason::SecurityAdvisoryCredit => "security_advisory_credit",
            Reason::ApprovalRequested => "approval_requested",
            Reason::Push => "push",
            Reason::ReadyForReview => "ready_for_review",
            Reason::Subscribed => "subscribed",
            Reason::Invitation => "invitation",
            Reason::YourActivity => "your_activity",
            Reason::Saved => "saved",
            Reason::MemberFeatureRequested => "member_feature_requested",
            Reason::AgentSessionFinished => "agent_session_finished",
        }
    }

    /// Exact parse of a stored value (`as_str` inverse).
    pub fn parse(s: &str) -> Option<Reason> {
        Reason::ALL.into_iter().find(|r| r.as_str() == s)
    }

    /// `Newsies::Reasons.valid_reason_from` (reasons.rb:29-51): prefix match of
    /// a free-form reason string to a stored reason. Order of the arms matters.
    pub fn valid_reason_from(s: &str) -> Option<Reason> {
        let p = |prefix: &str| s.starts_with(prefix);
        Some(if p("comment") {
            Reason::Comment
        } else if p("author") {
            Reason::Author
        } else if p("mention") {
            Reason::Mention
        } else if p("team") {
            Reason::TeamMention
        } else if p("assign") {
            Reason::Assign
        } else if p("review_requested") {
            Reason::ReviewRequested
        } else if p("security_alert") {
            Reason::SecurityAlert
        } else if p("security_advisory_credit") {
            Reason::SecurityAdvisoryCredit
        } else if p("manual") {
            Reason::Manual
        } else if p("closed") || p("open") || p("reopen") || p("merge") || p("state_change") {
            // /\A(closed|(re)?open|merge)/ and /\Astate_change/
            Reason::StateChange
        } else if p("push") {
            Reason::Push
        } else if p("ready_for_review") {
            Reason::ReadyForReview
        } else if p("ci_activity") {
            Reason::CiActivity
        } else if p("approval_requested") {
            Reason::ApprovalRequested
        } else if p("list") || p("thread_type") || p("domain_subscription") {
            Reason::Subscribed
        } else if p("member_feature_requested") {
            Reason::MemberFeatureRequested
        } else if p("agent_session_finished") {
            Reason::AgentSessionFinished
        } else {
            return None;
        })
    }

    /// `Reasons::LowPriority` (reasons.rb:11): never override an existing
    /// thread-subscription reason.
    pub fn is_low_priority(self) -> bool {
        matches!(
            self,
            Reason::TeamMention | Reason::Comment | Reason::Manual | Reason::Push | Reason::ReviewRequested
        )
    }

    /// `Newsies::Service#forced_reason?` (service.rb:1004): a reason that is
    /// not low priority clobbers the stored reason.
    pub fn is_forced(self) -> bool {
        !self.is_low_priority()
    }

    /// `Reasons::Participating` (reasons.rb:15): selects the participant
    /// delivery settings and busts thread mutes for email (CC instead of BCC).
    pub fn is_participating(self) -> bool {
        self.is_low_priority()
            || matches!(
                self,
                Reason::Author
                    | Reason::Mention
                    | Reason::Assign
                    | Reason::StateChange
                    | Reason::YourActivity
                    | Reason::SecurityAdvisoryCredit
            )
    }

    /// `NotificationEntry::PARTICIPATING_REASONS` (notification_entry.rb:50):
    /// the `participating=true` list filter. Differs from `is_participating`
    /// (includes `invitation`, excludes `push` and `your_activity`).
    pub fn is_participating_entry(self) -> bool {
        matches!(
            self,
            Reason::Comment
                | Reason::Mention
                | Reason::Author
                | Reason::TeamMention
                | Reason::Assign
                | Reason::Manual
                | Reason::StateChange
                | Reason::Invitation
                | Reason::ReviewRequested
                | Reason::SecurityAdvisoryCredit
        )
    }

    /// `NotificationEntry::FOCUS_REASONS` (notification_entry.rb:70).
    pub fn is_focus(self) -> bool {
        matches!(
            self,
            Reason::Assign | Reason::Mention | Reason::ReviewRequested | Reason::MemberFeatureRequested
        )
    }

    /// `NotificationEntry::CLIENT_APPS_IMPORTANT_REASONS` (notification_entry.rb:78).
    pub fn is_client_apps_important(self) -> bool {
        matches!(
            self,
            Reason::Assign | Reason::Author | Reason::Manual | Reason::Mention | Reason::ReviewRequested
        )
    }
}

/// `ReasonsConverter::REASONS_MAPPING` (hydro_notifyd_deliver_web_job.rb:60-75):
/// maps a notifyd reason to a newsies reason. Unknown reasons map to `None`
/// and are dropped. Note that legacy does not map `review_requested`,
/// `security_alert` or `ready_for_review` here even though
/// `review_requested` appears in the precedence order.
pub fn convert_notifyd_reason(s: &str) -> Option<Reason> {
    Some(match s {
        "approval_requested" => Reason::ApprovalRequested,
        "assign" => Reason::Assign,
        "author" => Reason::Author,
        "ci_activity" => Reason::CiActivity,
        "comment" => Reason::Comment,
        "list_subscription" => Reason::Subscribed,
        "manual" => Reason::Manual,
        "mention" => Reason::Mention,
        "state_change" => Reason::StateChange,
        "subscribed" => Reason::Subscribed,
        "team_mention" => Reason::TeamMention,
        "thread_type_subscription" => Reason::Subscribed,
        "member_feature_requested" => Reason::MemberFeatureRequested,
        "agent_session_finished" => Reason::AgentSessionFinished,
        _ => return None,
    })
}

const DEFAULT_REASON_ORDER: [Reason; 9] = [
    Reason::Mention,
    Reason::TeamMention,
    Reason::Assign,
    Reason::ReviewRequested,
    Reason::Comment,
    Reason::Manual,
    Reason::Author,
    Reason::StateChange,
    Reason::Subscribed,
];

/// For issues `assign` wins over `mention` (hydro_notifyd_deliver_web_job.rb:52-58).
const ISSUE_REASON_ORDER: [Reason; 9] = [
    Reason::Assign,
    Reason::Mention,
    Reason::TeamMention,
    Reason::ReviewRequested,
    Reason::Comment,
    Reason::Manual,
    Reason::Author,
    Reason::StateChange,
    Reason::Subscribed,
];

/// Precedence rank of a reason for a subject type; lower wins. Reasons not in
/// the order rank last (`order.index(reason) || order.count`).
/// `subject_type` is the legacy class name of the event subject ("Issue",
/// "PullRequest", "IssueComment", ...); only "Issue" changes the order.
pub fn precedence_rank(subject_type: &str, reason: Reason) -> usize {
    let order: &[Reason] = if subject_type == "Issue" { &ISSUE_REASON_ORDER } else { &DEFAULT_REASON_ORDER };
    order.iter().position(|r| *r == reason).unwrap_or(order.len())
}

/// `ReasonsConverter.sort` (job.rb:83-87): stable sort by precedence.
pub fn sort_reasons(subject_type: &str, reasons: &mut [Reason]) {
    reasons.sort_by_key(|r| precedence_rank(subject_type, *r));
}

/// `HydroNotifydDeliverWebJob#delivery_reason` (job.rb:215-219): the single
/// reason a web notification is delivered with. Takes already-normalized
/// reasons; use `convert_notifyd_reason` first for raw notifyd strings.
pub fn delivery_reason(subject_type: &str, reasons: &[Reason]) -> Option<Reason> {
    let mut v = reasons.to_vec();
    sort_reasons(subject_type, &mut v);
    v.first().copied()
}

/// `delivery_reason` over raw notifyd reason strings (convert, then sort).
pub fn delivery_reason_from_notifyd(subject_type: &str, reasons: &[&str]) -> Option<Reason> {
    let converted: Vec<Reason> = reasons.iter().filter_map(|r| convert_notifyd_reason(r)).collect();
    delivery_reason(subject_type, &converted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for r in Reason::ALL {
            assert_eq!(Reason::parse(r.as_str()), Some(r));
        }
    }

    #[test]
    fn valid_reason_from_prefixes() {
        assert_eq!(Reason::valid_reason_from("team_mention"), Some(Reason::TeamMention));
        assert_eq!(Reason::valid_reason_from("reopened"), Some(Reason::StateChange));
        assert_eq!(Reason::valid_reason_from("merged"), Some(Reason::StateChange));
        assert_eq!(Reason::valid_reason_from("list"), Some(Reason::Subscribed));
        assert_eq!(Reason::valid_reason_from("thread_type"), Some(Reason::Subscribed));
        assert_eq!(Reason::valid_reason_from("thread"), None);
        assert_eq!(Reason::valid_reason_from("bogus"), None);
    }

    #[test]
    fn groups() {
        assert!(Reason::Comment.is_low_priority() && !Reason::Mention.is_low_priority());
        assert!(Reason::Mention.is_forced());
        assert!(Reason::Push.is_participating() && !Reason::Push.is_participating_entry());
        assert!(Reason::Invitation.is_participating_entry() && !Reason::Invitation.is_participating());
        assert!(!Reason::Subscribed.is_participating());
    }

    #[test]
    fn precedence() {
        let rs = [Reason::Author, Reason::Assign, Reason::Mention];
        assert_eq!(delivery_reason("PullRequest", &rs), Some(Reason::Mention));
        assert_eq!(delivery_reason("Issue", &rs), Some(Reason::Assign));
        assert_eq!(delivery_reason("Issue", &[Reason::CiActivity, Reason::Subscribed]), Some(Reason::Subscribed));
        assert_eq!(delivery_reason("Issue", &[]), None);
        assert_eq!(
            delivery_reason_from_notifyd("IssueComment", &["list_subscription", "review_requested", "comment"]),
            Some(Reason::Comment)
        );
    }
}
