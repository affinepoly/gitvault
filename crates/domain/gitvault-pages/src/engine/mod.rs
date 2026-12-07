//! The Pages build and deployment engine (roadmap item 6): what legacy
//! does with `PageBuildJob`, `GitVault::Pages::Builder`, the
//! `page-build` scripts and the `pages-deployer` service.
//!
//! Flow:
//! 1. A push to a site's source branch ([`consumer::PushTrigger`], an
//!    outbox consumer) or a build request ([`consumer::QueueingBuilder`],
//!    the API's [`crate::ports::PagesBuilder`]) queues a build
//!    ([`queue::BuildQueue`]).
//! 2. The [`worker::BuildWorker`] claims it under a lease and the
//!    [`runner::BuildRunner`] runs it: it records a `building` build, lists
//!    the source directory of the commit through the git layer
//!    ([`source::SourceTree`]; nothing is checked out and no program is run
//!    on user input), decides what to publish and checks the limits
//!    ([`generator::SiteGenerator`], [`limits::BuildLimits`]), stores the
//!    files and a manifest in the content-addressed [`store::SiteStore`],
//!    activates the manifest for the site (atomic, highest sequence wins),
//!    and records the build, the deployment's revision, the page status
//!    and the deployment status ([`statuses::DeploymentStatuses`]).
//! 3. [`reader::PagesSiteReader`] resolves a host and path to a stored
//!    file with the content type chosen at build time.
//!
//! Jekyll is not run (see [`generator`] for what is published instead).
//! Workflow (Actions) deployments of uploaded artifacts are not handled
//! yet: [`statuses::EngineDeployer`] refuses them.

pub mod consumer;
pub mod content_type;
pub mod generator;
pub mod limits;
pub mod manifest;
pub mod path;
pub mod reader;
pub mod runner;
pub mod source;
pub mod statuses;
pub mod store;
pub mod queue;
pub mod worker;

#[cfg(test)]
mod tests;
