//! gitvault-pages: GitVault Pages sites.
//!
//! Ported from `packages/artifacts/app/models/page.rb` and `page/*.rb`, and
//! the rules of `app/api/repository_pages.rb`.
//!
//! - [`site`]: the `Page` model: source branch and directory, build type
//!   (legacy or workflow), visibility, soft deletion.
//! - [`cname`]: custom domain normalization and validation, and the plan for
//!   committing the `CNAME` file.
//! - [`protected_domain`]: verified domains, the TXT challenge and the
//!   verification state machine.
//! - [`domain_name`]: punycode, the public suffix port, parent domains.
//! - [`certificate`]: HTTPS certificate states as data.
//! - [`url`]: the site URL and the HTTPS availability rules.
//! - [`build`]: page builds.
//! - [`deployment`]: deployment records and artifact checks.
//! - [`health`]: the DNS health check report.
//! - [`policy`]: the endpoint rules and their errors.
//! - [`ports`], [`memory`], [`files`]: ports, in-memory adapters, and git
//!   reads through `gitvault-git`.
//! - [`engine`]: builds and deployments: the build queue and worker, site
//!   generation from git (no Jekyll), the content-addressed site store and
//!   the site reader.
//!
//! Not here: serving on the Pages hosts (roadmap item 7), the Actions
//! workflow, the CDN and ACME. Those are behind [`engine::reader`],
//! [`ports::PagesDeployer`], [`ports::HealthChecker`] and
//! [`ports::CertificateStore`].

pub mod build;
pub mod certificate;
pub mod cname;
pub mod deployment;
pub mod domain_name;
pub mod engine;
pub mod files;
pub mod health;
pub mod memory;
pub mod policy;
pub mod ports;
pub mod protected_domain;
pub mod settings;
pub mod site;
pub mod url;
