//! Git adapters for gitvault, built on the git CLI: compare-and-swap ref
//! updates and ref reads (`refs`, fundamental 01), object reads (`objects`),
//! comparisons (`compare`), merge commits (`merge`) and pre-receive hook
//! scripts (`hooks`). Every git command runs through [`runner::GitRunner`].

mod cli;
pub mod compare;
pub mod hooks;
mod locator;
pub mod merge;
pub mod objects;
pub mod parse;
mod refs;
pub mod rev;
pub mod runner;
#[cfg(test)]
mod test_support;

pub use cli::GitCli;
pub use locator::{FlatLocator, RepoLocator};
