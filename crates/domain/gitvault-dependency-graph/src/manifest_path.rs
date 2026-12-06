//! Which repository paths are dependency manifests, ported from
//! `packages/security_products/app/models/dependency_manifest_file.rb` and
//! `dependency_graph_vendor_regex.rb`. Dependency review uses this to pick
//! the changed manifests of a diff (`dependency_review_helper.rb:80`).
//!
//! This is the only manifest knowledge the monolith has: reading manifest
//! contents is done by the dependency graph service, see
//! [`crate::ports::ManifestParser`].

use crate::ecosystem::PackageManager;

/// `DependencyManifestFile.corresponding_manifest_type` symbols.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManifestType {
    ActionsWorkflow,
    Gemfile,
    GemfileLock,
    Gemspec,
    PackageJson,
    PackageLockJson,
    YarnLock,
    PnpmLock,
    RequirementsTxt,
    Pipfile,
    PipfileLock,
    SetupPy,
    ProjectToml,
    PoetryLock,
    UvLock,
    PomXml,
    Nuspec,
    Csproj,
    Vbproj,
    Vcxproj,
    Fsproj,
    PackageConfig,
    ComposerJson,
    ComposerLock,
    GoMod,
    CargoLock,
    CargoToml,
    PubspecYaml,
    PubspecLock,
    PackageResolved,
    CondaYaml,
    DenoJson,
}

/// The last path segment (`(\A|\/)name\z`).
fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn ci_eq(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn ci_ends(a: &str, suffix: &str) -> bool {
    a.len() >= suffix.len() && a.is_char_boundary(a.len() - suffix.len()) && ci_eq(&a[a.len() - suffix.len()..], suffix)
}

/// `NODE_MODULES_PATTERN = /(\A|\/)(.*)?node_modules(\z|\/)/i`: any
/// segment that ends in `node_modules`.
fn in_node_modules(path: &str) -> bool {
    path.split('/').any(|seg| ci_ends(seg, "node_modules"))
}

/// `ACTIONS_WORKFLOW_PATTERN = /\A\.gitvault\/workflows\/[^\/]+\.ya?ml\z/i`.
fn is_actions_workflow(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix(".gitvault/workflows/") else { return false };
    !rest.contains('/') && (rest.len() > 4 && rest.ends_with(".yml") || rest.len() > 5 && rest.ends_with(".yaml"))
}

/// `REQUIREMENTS_TXT_PATTERN = /(?:\-|\.|\_|\A|\/)requirements[^\s]*\.txt\Z/i`.
fn is_requirements_txt(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let lower = lower.strip_suffix('\n').unwrap_or(&lower);
    lower.match_indices("requirements").any(|(i, _)| {
        let before_ok = i == 0 || matches!(lower.as_bytes()[i - 1], b'-' | b'.' | b'_' | b'/');
        let rest = &lower[i + "requirements".len()..];
        before_ok && rest.ends_with(".txt") && !rest[..rest.len() - 4].chars().any(char::is_whitespace)
    })
}

/// `REQUIRE_TXT_PATTERN = /(?:[^\s|\.]*)require(?:(?:\-|\_|\/)[^\s|\.]*)?\.txt\Z/i`:
/// `require.txt`, or `require` + one of `-_/` + a run without whitespace,
/// `|` or `.` + `.txt`, at the end.
fn is_require_txt(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let lower = lower.strip_suffix('\n').unwrap_or(&lower);
    let Some(stem) = lower.strip_suffix(".txt") else { return false };
    stem.match_indices("require").any(|(i, _)| {
        let rest = &stem[i + "require".len()..];
        rest.is_empty()
            || (matches!(rest.as_bytes()[0], b'-' | b'_' | b'/')
                && !rest[1..].chars().any(|c| c.is_whitespace() || c == '|' || c == '.'))
    })
}

/// `xxx.csproj`-style patterns `/(\A|\/)(.*)?\.ext\z/i` and `/\.ext\z/i`.
fn has_ext(path: &str, ext: &str) -> bool {
    ci_ends(path, ext)
}

/// `DependencyManifestFile.corresponding_manifest_type`.
pub fn manifest_type(path: &str) -> Option<ManifestType> {
    use ManifestType::*;
    if in_node_modules(path) {
        return None;
    }
    if is_actions_workflow(path) {
        return Some(ActionsWorkflow);
    }
    if is_vendored(path) {
        return None;
    }
    let base = basename(path);
    let is = |n: &str| ci_eq(base, n);
    let t = if is("gemfile") || is("gems.rb") {
        Gemfile
    } else if is("gemfile.lock") || is("gems.locked") {
        GemfileLock
    } else if has_ext(path, ".gemspec") {
        Gemspec
    } else if is("package.json") {
        PackageJson
    } else if is("package-lock.json") {
        PackageLockJson
    } else if is("yarn.lock") {
        YarnLock
    } else if is("pnpm-lock.yaml") {
        PnpmLock
    } else if is_requirements_txt(path) || is_require_txt(path) {
        RequirementsTxt
    } else if is("pipfile") {
        Pipfile
    } else if is("pipfile.lock") {
        PipfileLock
    } else if is("setup.py") {
        SetupPy
    } else if is("pyproject.toml") {
        ProjectToml
    } else if is("poetry.lock") {
        PoetryLock
    } else if is("uv.lock") {
        UvLock
    } else if is("pom.xml") {
        PomXml
    } else if has_ext(path, ".nuspec") {
        Nuspec
    } else if has_ext(path, ".csproj") {
        Csproj
    } else if has_ext(path, ".vbproj") {
        Vbproj
    } else if has_ext(path, ".vcxproj") {
        Vcxproj
    } else if has_ext(path, ".fsproj") {
        Fsproj
    } else if is("packages.config") {
        PackageConfig
    } else if is("composer.json") {
        ComposerJson
    } else if is("composer.lock") {
        ComposerLock
    } else if is("go.mod") {
        GoMod
    } else if is("cargo.lock") {
        CargoLock
    } else if is("cargo.toml") {
        CargoToml
    } else if is("pubspec.yaml") || is("pubspec.yml") {
        PubspecYaml
    } else if is("pubspec.lock") {
        PubspecLock
    } else if is("package.resolved") {
        PackageResolved
    } else if is("environment.yaml") || is("environment.yml") {
        CondaYaml
    } else if is("deno.json") || is("deno.jsonc") {
        DenoJson
    } else {
        return None;
    };
    Some(t)
}

/// `DependencyManifestFile.recognized_path?`.
pub fn recognized_path(path: &str) -> bool {
    manifest_type(path).is_some()
}

/// `DependencyManifestFile.corresponding_package_type`, as the graph's
/// package manager.
pub fn package_manager(path: &str) -> Option<PackageManager> {
    use ManifestType::*;
    Some(match manifest_type(path)? {
        Gemfile | GemfileLock | Gemspec => PackageManager::Rubygems,
        PackageJson | PackageLockJson | YarnLock | PnpmLock | DenoJson => PackageManager::Npm,
        RequirementsTxt | Pipfile | PipfileLock | SetupPy | ProjectToml | PoetryLock | UvLock | CondaYaml => {
            PackageManager::Pip
        }
        PomXml => PackageManager::Maven,
        ComposerJson | ComposerLock => PackageManager::Composer,
        Nuspec | Csproj | Vbproj | Fsproj | Vcxproj | PackageConfig => PackageManager::Nuget,
        GoMod => PackageManager::Go,
        ActionsWorkflow => PackageManager::Actions,
        CargoLock | CargoToml => PackageManager::Rust,
        PubspecYaml | PubspecLock => PackageManager::Pub,
        PackageResolved => PackageManager::Swift,
    })
}

/// Literal alternatives of the `(^|/)(...)` group of `DependencyGraphVendorRegex::Regex`.
const ANCHORED: &[&str] = &[
    "cache/",
    "dist/",
    "cpplint.py",
    "node_modules/",
    ".yarn/releases/",
    ".yarn/plugins/",
    ".yarn/sdks/",
    ".yarn/versions/",
    ".yarn/unplugged/",
    "bower_components/",
    "erlang.mk",
    "godeps/_workspace/",
    "testdata/",
    "vendor/",
    "vendors/",
    "bootstrap-datepicker/",
    ".sublime-project",
    ".sublime-workspace",
    ".vscode/",
    "ace-builds/",
    "mathjax/",
    "admin_media/",
    "env/",
    "carthage/",
    "sparkle/",
    "crashlytics.framework/",
    "fabric.framework/",
    "buddybuildsdk.framework/",
    "realm.framework",
    "realmswift.framework",
    "gradle/wrapper/",
    ".mvn/wrapper/",
    "extjs/.sencha/",
    "extjs/docs/",
    "extjs/builds/",
    "extjs/cmd/",
    "extjs/examples/",
    "extjs/locale/",
    "extjs/packages/",
    "extjs/plugins/",
    "extjs/resources/",
    "extjs/src/",
    "extjs/welcome/",
    "tests/fixtures/",
    "test/fixtures/",
    "specs/fixtures/",
    "spec/fixtures/",
    "inst/extdata/",
    "puphpet/",
    ".google_apis/",
    ".obsidian/",
    "extern/",
    "external/",
    "externals/",
];

/// The parts of the anchored group that are not plain literals.
fn anchored_special(s: &str) -> bool {
    // [vv]+endor/
    let vs = s.bytes().take_while(|&b| b == b'v').count();
    if vs >= 1 && s[vs..].starts_with("endor/") {
        return true;
    }
    // tiny_mce/(langs|plugins|themes|utils)
    if let Some(r) = s.strip_prefix("tiny_mce/") {
        if ["langs", "plugins", "themes", "utils"].iter().any(|p| r.starts_with(p)) {
            return true;
        }
    }
    // [cc]ode[mm]irror/(\d+\.\d+/)?(lib|mode|theme|addon|keymap|demo)
    if let Some(mut r) = s.strip_prefix("codemirror/") {
        let starts = |r: &str| ["lib", "mode", "theme", "addon", "keymap", "demo"].iter().any(|p| r.starts_with(p));
        if starts(r) {
            return true;
        }
        let d1 = r.bytes().take_while(u8::is_ascii_digit).count();
        if d1 > 0 && r[d1..].starts_with('.') {
            r = &r[d1 + 1..];
            let d2 = r.bytes().take_while(u8::is_ascii_digit).count();
            if d2 > 0 && r[d2..].starts_with('/') && starts(&r[d2 + 1..]) {
                return true;
            }
        }
    }
    // docs?/_?(build|themes?|templates?|static)/
    for prefix in ["docs/", "doc/"] {
        if let Some(r) = s.strip_prefix(prefix) {
            let r = r.strip_prefix('_').unwrap_or(r);
            if ["build/", "theme/", "themes/", "template/", "templates/", "static/"].iter().any(|p| r.starts_with(p)) {
                return true;
            }
        }
    }
    // [pp]ackages\/.+\.\d+\/
    if let Some(r) = s.strip_prefix("packages/") {
        let b = r.as_bytes();
        for i in 1..b.len() {
            if b[i] == b'.' {
                let d = b[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
                if d > 0 && b.get(i + 1 + d) == Some(&b'/') {
                    return true;
                }
            }
        }
    }
    false
}

/// `DependencyGraphVendorRegex::Regex` (case sensitive).
pub fn is_vendored(path: &str) -> bool {
    if path.starts_with("Dependencies/") || path.starts_with("dependencies/") {
        return true;
    }
    if path.starts_with("debian/") || path.starts_with("deps/") {
        return true;
    }
    if path.contains(".xctemplate/") || path.contains(".imageset/") {
        return true;
    }
    // (3rd|[Tt]hird)[-_]?[Pp]arty/ anywhere
    for i in (0..path.len()).filter(|&i| path.is_char_boundary(i)) {
        let s = &path[i..];
        let rest = ["3rd", "Third", "third"].iter().find_map(|p| s.strip_prefix(p));
        let Some(r) = rest else { continue };
        let r = r.strip_prefix(['-', '_']).unwrap_or(r);
        if r.starts_with("Party/") || r.starts_with("party/") {
            return true;
        }
    }
    let starts = std::iter::once(0).chain(path.match_indices('/').map(|(i, _)| i + 1));
    for st in starts {
        let s = &path[st..];
        if ANCHORED.iter().any(|a| s.starts_with(a)) || anchored_special(s) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_manifests() {
        assert_eq!(manifest_type("Gemfile.lock"), Some(ManifestType::GemfileLock));
        assert_eq!(manifest_type("src/package-lock.json"), Some(ManifestType::PackageLockJson));
        assert_eq!(manifest_type("go.sum"), None);
        assert_eq!(manifest_type("app/Cargo.lock"), Some(ManifestType::CargoLock));
        assert_eq!(manifest_type(".gitvault/workflows/ci.yml"), Some(ManifestType::ActionsWorkflow));
        assert_eq!(manifest_type("requirements-dev.txt"), Some(ManifestType::RequirementsTxt));
        assert_eq!(manifest_type("node_modules/x/package.json"), None);
        assert_eq!(manifest_type("vendor/x/Gemfile"), None);
        assert_eq!(manifest_type("third_party/Gemfile"), None);
        assert_eq!(manifest_type("a/docs/_build/package.json"), None);
        assert_eq!(manifest_type("packages/foo.1.2/x.csproj"), None);
        assert_eq!(manifest_type("Vendor/Gemfile"), Some(ManifestType::Gemfile));
        assert_eq!(package_manager("Cargo.toml"), Some(PackageManager::Rust));
        assert!(recognized_path("lib/thing.gemspec"));
    }
}
