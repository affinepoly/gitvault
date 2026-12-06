//! Content reports and minimize reasons, as data.

/// `AbuseReport` `enum :reason` (packages/community_and_safety/app/models/abuse_report.rb:36);
/// stored as the index. GraphQL `AbuseReportReason`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AbuseReportReason {
    Unspecified,
    Abuse,
    OffTopic,
    Spam,
}

impl AbuseReportReason {
    pub const ALL: [Self; 4] = [Self::Unspecified, Self::Abuse, Self::OffTopic, Self::Spam];

    pub fn db_value(self) -> u8 {
        self as u8
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Unspecified => "unspecified",
            Self::Abuse => "abuse",
            Self::OffTopic => "off_topic",
            Self::Spam => "spam",
        }
    }

    pub fn from_db(v: u8) -> Option<Self> {
        Self::ALL.get(v as usize).copied()
    }
}

/// The duplicate-report validation message
/// (`validates_uniqueness_of :reported_content_id`, abuse_report.rb:25):
/// full message "Reported content cannot be reported more than once".
pub const DUPLICATE_REPORT_MESSAGE: &str = "cannot be reported more than once";

/// `ReportedContentClassifiers` (app/platform/enums/reported_content_classifiers.rb):
/// why content is reported or minimized. The value is what
/// `comment_hidden_classifier` stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Classifier {
    Spam,
    Abuse,
    OffTopic,
    Outdated,
    Duplicate,
    Resolved,
    LowQuality,
}

impl Classifier {
    pub const ALL: [Self; 7] =
        [Self::Spam, Self::Abuse, Self::OffTopic, Self::Outdated, Self::Duplicate, Self::Resolved, Self::LowQuality];

    /// The stored value.
    pub fn value(self) -> &'static str {
        match self {
            Self::Spam => "spam",
            Self::Abuse => "abuse",
            Self::OffTopic => "off-topic",
            Self::Outdated => "outdated",
            Self::Duplicate => "duplicate",
            Self::Resolved => "resolved",
            Self::LowQuality => "low-quality",
        }
    }

    /// The GraphQL enum name.
    pub fn graphql_name(self) -> &'static str {
        match self {
            Self::Spam => "SPAM",
            Self::Abuse => "ABUSE",
            Self::OffTopic => "OFF_TOPIC",
            Self::Outdated => "OUTDATED",
            Self::Duplicate => "DUPLICATE",
            Self::Resolved => "RESOLVED",
            Self::LowQuality => "LOW_QUALITY",
        }
    }

    /// Visible only on the hosted (dotcom) environment: `SPAM`, `ABUSE`,
    /// `LOW_QUALITY`.
    pub fn dotcom_only(self) -> bool {
        matches!(self, Self::Spam | Self::Abuse | Self::LowQuality)
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.value() == value)
    }
}

/// Who minimized a comment (`GitVault::MinimizeComment::ROLES`,
/// lib/github/minimize_comment.rb:5-9), stored in `comment_hidden_by`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MinimizedBy {
    Author,
    Maintainer,
    Staff,
}

impl MinimizedBy {
    pub fn db_value(self) -> u8 {
        self as u8
    }

    /// `set_minimized` (minimize_comment.rb:21-34): staff when requested by a
    /// site admin; else maintainer with push access, else author.
    pub fn for_actor(staff_requested: bool, site_admin: bool, can_push: bool) -> Self {
        if staff_requested && site_admin {
            Self::Staff
        } else if can_push {
            Self::Maintainer
        } else {
            Self::Author
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data() {
        assert_eq!(AbuseReportReason::from_db(2), Some(AbuseReportReason::OffTopic));
        assert_eq!(Classifier::parse("off-topic"), Some(Classifier::OffTopic));
        assert_eq!(MinimizedBy::for_actor(true, false, true), MinimizedBy::Maintainer);
    }
}
