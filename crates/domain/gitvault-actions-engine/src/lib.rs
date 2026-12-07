//! The Actions run engine: workflow runs, jobs and steps; self-hosted
//! runner registration and job assignment over the runner's "runner
//! admin" and broker protocol; job runtime tokens, job tokens
//! (`GITHUB_TOKEN`) and OIDC ID tokens; step and job logs; environment
//! protection gates.
//!
//! The engine keeps its rows behind [`store::EngineStore`] (in memory:
//! [`store::MemEngineStore`]) and its logs behind [`ports::LogStore`]
//! (filesystem: [`logs::FsLogStore`]). Everything else it needs from the
//! application comes through [`ports::EngineHost`], passed on each call.
//!
//! Safe behaviour this crate guarantees:
//! - every credential is a random opaque token stored only as a SHA-256
//!   digest, with a single purpose (registration, removal, runner access,
//!   job runtime) and an expiry; runtime tokens are revoked when their job
//!   ends, and job tokens are revoked through the host;
//! - runs from fork pull requests get no secrets and a read-only job
//!   token unless the repository allows otherwise;
//! - runners receive only jobs of repositories their runner group allows;
//! - every URL handed to a runner is built from the configured service
//!   URL, never from request or workflow data, and the server never
//!   fetches workflow-controlled URLs;
//! - error messages never contain token or secret values.



pub mod crypto;
pub mod engine;
pub mod error;
pub mod jobs;
pub mod message;
pub mod oidc;
pub mod planner;
pub mod runners;
pub mod runs;
pub mod secrets;
pub mod logs;
pub mod model;
pub mod ports;
pub mod store;

pub use engine::{Engine, EngineConfig};
pub use error::EngineError;
