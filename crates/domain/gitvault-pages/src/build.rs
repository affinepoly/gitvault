//! Page builds (`Page::Build`, `page/build.rb`).

use crate::site::BuildStatus;

/// Durations are capped at one day, in milliseconds (`build.rb:58,103`).
pub const MAX_DURATION_MS: i64 = 24 * 3600 * 1000;

/// A row of `page_builds`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageBuild {
    pub id: u64,
    pub page_id: u64,
    pub status: BuildStatus,
    pub error: Option<String>,
    /// `None` for deploy-key pushes (`Build#pusher`).
    pub pusher_id: Option<u64>,
    pub commit: Option<String>,
    /// Milliseconds.
    pub duration: i64,
    pub page_deployment_id: Option<u64>,
    /// Build warnings, one per line (the Jekyll warning, files left out).
    /// Not in the API (legacy mails warnings, `PagesMailer.build_warning`);
    /// not a legacy column.
    pub warning: Option<String>,
    /// Unix seconds.
    pub created_at: i64,
    pub updated_at: i64,
}

impl PageBuild {
    /// `Page::Build.track` (`build.rb:39`): a new build in `building`.
    pub fn track(page_id: u64, commit: Option<String>, pusher_id: Option<u64>, deployment: Option<u64>, now: i64) -> Self {
        Self {
            id: 0,
            page_id,
            status: BuildStatus::Building,
            error: None,
            pusher_id: pusher_id.filter(|id| *id != 0),
            commit,
            duration: 0,
            page_deployment_id: deployment,
            warning: None,
            created_at: now,
            updated_at: now,
        }
    }

    fn clamp(duration: i64) -> i64 {
        if duration >= MAX_DURATION_MS {
            MAX_DURATION_MS
        } else {
            duration
        }
    }

    /// `#complete!` (`build.rb:102`).
    pub fn complete(&mut self, duration_ms: i64, now: i64) {
        self.duration = Self::clamp(duration_ms);
        self.error = None;
        self.status = BuildStatus::Built;
        self.updated_at = now;
    }

    /// `#error!` (`build.rb:57`).
    pub fn fail(&mut self, message: impl Into<String>, duration_ms: i64, now: i64) {
        self.duration = Self::clamp(duration_ms);
        self.error = Some(message.into());
        self.status = BuildStatus::Errored;
        self.updated_at = now;
    }

    /// `Page#fail_build` (`page.rb:1177`) uses this message.
    pub const CANCELLED_MESSAGE: &'static str = "Page build failed.";
}

/// `Page#builds` is ordered by `updated_at desc` (`page.rb:43`); ties keep
/// the newest id first.
pub fn sort_builds(builds: &mut [PageBuild]) {
    builds.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle() {
        let mut b = PageBuild::track(1, Some("abc".into()), Some(0), None, 5);
        assert_eq!(b.pusher_id, None);
        assert_eq!(b.status, BuildStatus::Building);
        b.fail("boom", MAX_DURATION_MS * 2, 6);
        assert_eq!(b.duration, MAX_DURATION_MS);
        assert_eq!(b.status, BuildStatus::Errored);
        b.complete(10, 7);
        assert_eq!(b.error, None);
        assert_eq!(b.status, BuildStatus::Built);
    }
}
