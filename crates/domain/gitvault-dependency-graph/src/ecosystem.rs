//! Package managers: `Types::PackageManager` in dependency-graph-api
//! (`app/models/types.rb:13-29`), whose ids are the `PackageManager` proto
//! enum (`dependency_graph_api_pb.rb:455`), and the ecosystem names the
//! dependency review API prints (`DependencyReviewHelper::ECOSYSTEM_MAPPINGS`,
//! `app/helpers/dependency_review_helper.rb:9-22`).

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PackageManager {
    Unknown,
    Rubygems,
    Npm,
    Pip,
    Maven,
    Nuget,
    Composer,
    Go,
    Rust,
    Actions,
    Pub,
    Swift,
    Vcpkg,
}

impl PackageManager {
    pub const ALL: [PackageManager; 13] = [
        Self::Unknown,
        Self::Rubygems,
        Self::Npm,
        Self::Pip,
        Self::Maven,
        Self::Nuget,
        Self::Composer,
        Self::Go,
        Self::Rust,
        Self::Actions,
        Self::Pub,
        Self::Swift,
        Self::Vcpkg,
    ];

    /// The proto / database id.
    pub fn id(self) -> u8 {
        self as u8
    }

    /// `to_s`: the declared name, used in SPDX package names and ids.
    pub fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Rubygems => "rubygems",
            Self::Npm => "npm",
            Self::Pip => "pip",
            Self::Maven => "maven",
            Self::Nuget => "nuget",
            Self::Composer => "composer",
            Self::Go => "go",
            Self::Rust => "rust",
            Self::Actions => "actions",
            Self::Pub => "pub",
            Self::Swift => "swift",
            Self::Vcpkg => "vcpkg",
        }
    }

    pub fn human_name(self) -> &'static str {
        match self {
            Self::Unknown => "Unknown",
            Self::Rubygems => "RubyGems",
            Self::Npm => "NPM",
            Self::Pip => "pip",
            Self::Maven => "Maven",
            Self::Nuget => "NuGet",
            Self::Composer => "Composer",
            Self::Go => "Go modules",
            Self::Rust => "Rust",
            Self::Actions => "Actions",
            Self::Pub => "Pub",
            Self::Swift => "Swift",
            Self::Vcpkg => "vcpkg",
        }
    }

    pub fn purl_type(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Rubygems => "gem",
            Self::Npm => "npm",
            Self::Pip => "pypi",
            Self::Maven => "maven",
            Self::Nuget => "nuget",
            Self::Composer => "composer",
            Self::Go => "golang",
            Self::Rust => "cargo",
            Self::Actions => "gitvaultactions",
            Self::Pub => "pub",
            Self::Swift => "swift",
            Self::Vcpkg => "vcpkg",
        }
    }

    pub fn allows_named_versions(self) -> bool {
        self == Self::Actions
    }

    /// `PackageUrl#type_dg_api`: unknown types are `Unknown`.
    pub fn from_purl_type(t: &str) -> Self {
        let t = t.to_ascii_lowercase();
        Self::ALL.into_iter().find(|p| p.purl_type() == t).unwrap_or(Self::Unknown)
    }

    /// The `ecosystem` field of a dependency review change: `ECOSYSTEM_MAPPINGS[type]`,
    /// else the proto symbol downcased (`dependency_review_helper.rb:61`).
    pub fn review_ecosystem(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Rubygems => "rubygems",
            Self::Npm => "npm",
            Self::Pip => "pip",
            Self::Maven => "maven",
            Self::Nuget => "nuget",
            Self::Composer => "composer",
            Self::Go => "gomod",
            Self::Rust => "cargo",
            Self::Actions => "actions",
            // Upper case in legacy.
            Self::Pub => "PUB",
            Self::Swift => "swift",
            Self::Vcpkg => "package_manager_vcpkg",
        }
    }
}
