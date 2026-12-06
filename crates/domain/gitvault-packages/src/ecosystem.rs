//! Package types (ecosystems).
//!
//! Legacy has two lists: `Registry::Package` (v1, `enum :package_type,
//! { npm: 0, rubygems: 1, maven: 2, docker: 3, debian: 4, nuget: 5 }`,
//! `registry/package.rb:224-226`) and `PackageRegistry::Package::
//! PUBLICLY_SUPPORTED_TYPES = %i(container)` (`package_registry/package.rb:13`).
//! `docker` is the v1 Docker registry; `container` is its v2 successor.

use std::fmt;

/// A package type. `Debian` exists in the v1 enum but is not publicly
/// supported: the API rejects it like an unknown type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PackageType {
    Npm,
    Rubygems,
    Maven,
    Docker,
    Debian,
    Nuget,
    Container,
}

/// `Registry::Package::PUBLICLY_SUPPORTED_TYPES` (registry/package.rb:226).
pub const V1_PUBLIC_TYPES: [PackageType; 5] =
    [PackageType::Npm, PackageType::Rubygems, PackageType::Maven, PackageType::Docker, PackageType::Nuget];

/// `PackageRegistry::Package::PUBLICLY_SUPPORTED_TYPES` (package_registry/package.rb:13).
pub const V2_PUBLIC_TYPES: [PackageType; 1] = [PackageType::Container];

impl PackageType {
    pub const ALL: [PackageType; 7] = [
        PackageType::Npm,
        PackageType::Rubygems,
        PackageType::Maven,
        PackageType::Docker,
        PackageType::Debian,
        PackageType::Nuget,
        PackageType::Container,
    ];

    /// The lowercase name used in paths, the `package_type` parameter and
    /// JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            PackageType::Npm => "npm",
            PackageType::Rubygems => "rubygems",
            PackageType::Maven => "maven",
            PackageType::Docker => "docker",
            PackageType::Debian => "debian",
            PackageType::Nuget => "nuget",
            PackageType::Container => "container",
        }
    }

    /// Exact (case-sensitive) parse, as `package_type.to_sym` then
    /// `include?` in `app/api/packages.rb`.
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.as_str() == s)
    }

    /// Whether the REST API accepts this type at all (packages.rb:470,501:
    /// v1 public types or v2 public types; anything else is 422).
    pub fn publicly_supported(self) -> bool {
        V1_PUBLIC_TYPES.contains(&self) || V2_PUBLIC_TYPES.contains(&self)
    }

    /// The v1 integer column value (`enum :package_type`). `None` for the
    /// v2-only `container`.
    pub fn v1_code(self) -> Option<u8> {
        match self {
            PackageType::Npm => Some(0),
            PackageType::Rubygems => Some(1),
            PackageType::Maven => Some(2),
            PackageType::Docker => Some(3),
            PackageType::Debian => Some(4),
            PackageType::Nuget => Some(5),
            PackageType::Container => None,
        }
    }

    /// `PACKAGE_TYPE_SYM` (registry/package.rb:225).
    pub fn from_v1_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.v1_code() == Some(code))
    }

    /// `PRETTY_TYPE_NAMES` (registry/package.rb:228-235).
    pub fn pretty_name(self) -> &'static str {
        match self {
            PackageType::Npm => "npm",
            PackageType::Rubygems => "RubyGems",
            PackageType::Maven => "Maven",
            PackageType::Docker => "Docker",
            PackageType::Debian => "Debian",
            PackageType::Nuget => "NuGet",
            PackageType::Container => "Container",
        }
    }

    /// `LANGUAGE_TO_PACKAGE_TYPE` (registry/package.rb:237-243). Keys are
    /// the lowercase language names legacy uses.
    pub fn for_language(language: &str) -> Option<Self> {
        match language {
            "javascript" => Some(PackageType::Npm),
            "ruby" => Some(PackageType::Rubygems),
            "java" => Some(PackageType::Maven),
            "docker" => Some(PackageType::Docker),
            "c#" => Some(PackageType::Nuget),
            _ => None,
        }
    }

    /// Ecosystems whose v2 registry keeps a `latest` tag that is moved when
    /// the tagged version is deleted (`retag_latest_npm_version`,
    /// package_version.rb:497; rubygems via `retag_latest_version`, 547).
    pub fn keeps_latest_tag(self) -> bool {
        matches!(self, PackageType::Npm | PackageType::Rubygems)
    }
}

impl fmt::Display for PackageType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The v1 Docker registry's internal base-layer version, excluded from
/// counts and listings (`exclude_docker_base_layer`, package_version.rb:213-216).
pub fn is_docker_base_layer(package_type: PackageType, version: &str, original_name: Option<&str>) -> bool {
    const NAMES: [&str; 2] = ["docker-base-layer", "vdocker-base-layer"];
    package_type == PackageType::Docker
        && (NAMES.contains(&version) || original_name.is_some_and(|o| NAMES.contains(&o)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_is_exact_and_codes_round_trip() {
        assert_eq!(PackageType::parse("npm"), Some(PackageType::Npm));
        assert_eq!(PackageType::parse("NPM"), None);
        assert_eq!(PackageType::parse("actions"), None);
        for t in PackageType::ALL {
            if let Some(c) = t.v1_code() {
                assert_eq!(PackageType::from_v1_code(c), Some(t));
            }
        }
        assert!(!PackageType::Debian.publicly_supported());
        assert!(PackageType::Container.publicly_supported());
        assert_eq!(PackageType::for_language("c#"), Some(PackageType::Nuget));
    }

    #[test]
    fn base_layer_only_for_docker() {
        assert!(is_docker_base_layer(PackageType::Docker, "docker-base-layer", None));
        assert!(is_docker_base_layer(PackageType::Docker, "deleted_x", Some("vdocker-base-layer")));
        assert!(!is_docker_base_layer(PackageType::Npm, "docker-base-layer", None));
    }
}
