//! Pages build engine settings (`gitvault_pages::engine`).
//!
//! | Variable | Required | Default |
//! |---|---|---|
//! | `GITVAULT_PAGES_ROOT` | no | none: built sites are kept in memory. A directory for the content-addressed site store (created when missing) |
//! | `GITVAULT_PAGES_IN_PROCESS_BUILDS` | no | `false`. `true` queues builds for pushes from the in-process relay and runs a build worker in the server (development; deployments run `gitvault-worker`). Build requests through the API are queued either way |
//! | `GITVAULT_PAGES_DEV_SERVE` | no | `false`. `true` serves built sites at `/_pages/{host}/{path}` on the server's own origin. Development only: published sites belong on their own hosts |
//! | `GITVAULT_PAGES_MAX_SITE_BYTES` | no | `1073741824` (1 GiB) |
//! | `GITVAULT_PAGES_MAX_FILES` | no | `100000` |
//! | `GITVAULT_PAGES_MAX_FILE_BYTES` | no | `104857600` (100 MiB) |
//! | `GITVAULT_PAGES_BUILD_TIMEOUT_SECS` | no | `660` (11 minutes, as legacy) |

use std::path::PathBuf;
use std::time::Duration;

use gitvault_app::mount::repo::pages_engine::PagesEngineSettings;
use gitvault_pages::engine::limits::BuildLimits;

/// Reads [`PagesEngineSettings`] from the environment.
pub struct PagesConfig;

impl PagesConfig {
    /// Reads the settings through `get` (empty values are unset).
    ///
    /// # Parameters:
    /// - `get`: the variable lookup.
    ///
    /// # Returns
    /// The settings.
    ///
    /// # Errors
    /// `(variable, problem)` for an invalid setting.
    pub fn from_lookup(get: &impl Fn(&str) -> Option<String>) -> Result<PagesEngineSettings, (&'static str, String)> {
        let get = |k: &str| get(k).filter(|v| !v.is_empty());
        let flag = |k: &'static str| match get(k).as_deref() {
            None | Some("false" | "0") => Ok(false),
            Some("true" | "1") => Ok(true),
            Some(_) => Err((k, "must be true, false, 1 or 0".to_string())),
        };
        let number = |k: &'static str, default: u64| match get(k) {
            None => Ok(default),
            Some(v) => v.parse::<u64>().ok().filter(|n| *n > 0).ok_or((k, "must be a positive integer".to_string())),
        };
        let root = get("GITVAULT_PAGES_ROOT").map(PathBuf::from);
        if let Some(r) = &root {
            if r.exists() && !r.is_dir() {
                return Err(("GITVAULT_PAGES_ROOT", "is not a directory".into()));
            }
        }
        let d = BuildLimits::default();
        let limits = BuildLimits {
            max_site_bytes: number("GITVAULT_PAGES_MAX_SITE_BYTES", d.max_site_bytes)?,
            max_files: number("GITVAULT_PAGES_MAX_FILES", d.max_files)?,
            max_file_bytes: number("GITVAULT_PAGES_MAX_FILE_BYTES", d.max_file_bytes)?,
            timeout: Duration::from_secs(number("GITVAULT_PAGES_BUILD_TIMEOUT_SECS", d.timeout.as_secs())?),
        };
        Ok(PagesEngineSettings {
            root,
            in_process: flag("GITVAULT_PAGES_IN_PROCESS_BUILDS")?,
            dev_serve: flag("GITVAULT_PAGES_DEV_SERVE")?,
            limits,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(vars: &[(&str, &str)]) -> Result<PagesEngineSettings, (&'static str, String)> {
        let vars: Vec<(String, String)> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        PagesConfig::from_lookup(&|k: &str| vars.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()))
    }

    #[test]
    fn defaults_and_values() {
        assert_eq!(read(&[]).unwrap(), PagesEngineSettings::default());
        let s = read(&[
            ("GITVAULT_PAGES_IN_PROCESS_BUILDS", "true"),
            ("GITVAULT_PAGES_DEV_SERVE", "1"),
            ("GITVAULT_PAGES_MAX_FILES", "10"),
            ("GITVAULT_PAGES_BUILD_TIMEOUT_SECS", "5"),
        ])
        .unwrap();
        assert!(s.in_process && s.dev_serve);
        assert_eq!((s.limits.max_files, s.limits.timeout), (10, Duration::from_secs(5)));
        assert_eq!(read(&[("GITVAULT_PAGES_MAX_FILES", "0")]).unwrap_err().0, "GITVAULT_PAGES_MAX_FILES");
        assert_eq!(read(&[("GITVAULT_PAGES_DEV_SERVE", "yes")]).unwrap_err().0, "GITVAULT_PAGES_DEV_SERVE");
        assert_eq!(read(&[("GITVAULT_PAGES_ROOT", "/dev/null")]).unwrap_err().0, "GITVAULT_PAGES_ROOT");
    }
}
