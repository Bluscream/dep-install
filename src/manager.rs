//! Package managers: what they are called, where they exist and how they install.

use std::fmt;

/// A package manager this crate can drive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Manager {
    /// Windows Package Manager.
    Winget,
    /// Scoop (Windows, per user).
    Scoop,
    /// Chocolatey (Windows, needs admin).
    Choco,
    /// Homebrew (macOS, Linux).
    Brew,
    /// Flatpak from Flathub (Linux).
    Flatpak,
    /// Debian, Ubuntu and derivatives.
    Apt,
    /// Fedora, RHEL and derivatives.
    Dnf,
    /// Arch and derivatives.
    Pacman,
    /// openSUSE.
    Zypper,
    /// Package layering on ostree systems (needs a reboot).
    RpmOstree,
    /// Nix profiles (flakes).
    Nix,
}

/// Operating system family, as far as package managers care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Os {
    /// Windows.
    Windows,
    /// macOS.
    MacOs,
    /// Any Linux distribution.
    Linux,
    /// Anything else; no manager is offered.
    Other,
}

impl Os {
    /// The OS this program runs on.
    #[must_use]
    pub fn current() -> Self {
        match std::env::consts::OS {
            "windows" => Self::Windows,
            "macos" => Self::MacOs,
            "linux" => Self::Linux,
            _ => Self::Other,
        }
    }
}

/// Whether `id` is safe to put on a command line (also through `cmd.exe` and `sh -c`):
/// letters, digits and `. _ + @ / : -`, not starting with `-`, `/` or `.` (a switch or a
/// local path) and not a URL. Ids still come from the developer, not from users.
#[must_use]
pub fn valid_package_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with(['-', '/', '.'])
        && !id.contains("://")
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+@/:-".contains(c))
}

impl Manager {
    /// Every manager, in no particular order.
    pub const ALL: &'static [Self] = &[
        Self::Winget,
        Self::Scoop,
        Self::Choco,
        Self::Brew,
        Self::Flatpak,
        Self::Apt,
        Self::Dnf,
        Self::Pacman,
        Self::Zypper,
        Self::RpmOstree,
        Self::Nix,
    ];

    /// The executable that must be on `PATH` for this manager to be usable.
    #[must_use]
    pub const fn binary(self) -> &'static str {
        match self {
            Self::Winget => "winget",
            Self::Scoop => "scoop",
            Self::Choco => "choco",
            Self::Brew => "brew",
            Self::Flatpak => "flatpak",
            Self::Apt => "apt-get",
            Self::Dnf => "dnf",
            Self::Pacman => "pacman",
            Self::Zypper => "zypper",
            Self::RpmOstree => "rpm-ostree",
            Self::Nix => "nix",
        }
    }

    /// Whether this manager is meaningful on `os` at all.
    #[must_use]
    pub const fn supports(self, os: Os) -> bool {
        match self {
            Self::Winget | Self::Scoop | Self::Choco => matches!(os, Os::Windows),
            Self::Brew | Self::Nix => matches!(os, Os::MacOs | Os::Linux),
            Self::Flatpak
            | Self::Apt
            | Self::Dnf
            | Self::Pacman
            | Self::Zypper
            | Self::RpmOstree => {
                matches!(os, Os::Linux)
            }
        }
    }

    /// The distribution's own package manager, which cannot install on image-based
    /// (ostree) systems.
    #[must_use]
    pub const fn is_system(self) -> bool {
        matches!(self, Self::Apt | Self::Dnf | Self::Pacman | Self::Zypper)
    }

    /// Whether the install command must be run as administrator / root by us.
    /// Managers that ask for permission themselves (winget's UAC prompt, flatpak and
    /// rpm-ostree through polkit) return `false`.
    #[must_use]
    pub const fn needs_elevation(self) -> bool {
        matches!(self, Self::Choco) || self.is_system()
    }

    /// Whether the package is only usable after a reboot (layered ostree packages).
    #[must_use]
    pub const fn needs_reboot(self) -> bool {
        matches!(self, Self::RpmOstree)
    }

    /// Non-interactive install command line for `package` (program first).
    /// `package` must satisfy [`valid_package_id`].
    #[must_use]
    pub fn install_argv(self, package: &str) -> Vec<String> {
        let refresh;
        let nix_ref;
        let parts: &[&str] = match self {
            Self::Winget => &[
                "winget",
                "install",
                "--exact",
                "--id",
                package,
                "--source",
                "winget",
                "--silent",
                "--disable-interactivity",
                "--accept-package-agreements",
                "--accept-source-agreements",
            ],
            Self::Scoop => &["scoop", "install", package],
            Self::Choco => &["choco", "install", "-y", "--no-progress", package],
            Self::Brew => &["brew", "install", package],
            Self::Flatpak => &["flatpak", "install", "--noninteractive", "flathub", package],
            // A fresh system may have no package index yet; apt needs the refresh to find it.
            Self::Apt => {
                // Fixed PATH: `sudo` may keep the user's, which would pick the programs.
                // `;`, not `&&`: a broken third-party repo must not block the install.
                refresh = format!(
                    "PATH=/usr/sbin:/usr/bin:/sbin:/bin; export PATH; apt-get update; \
                     DEBIAN_FRONTEND=noninteractive apt-get install -y {package}"
                );
                &["sh", "-c", &refresh]
            }
            Self::Dnf => &["dnf", "install", "-y", package],
            Self::Pacman => &["pacman", "-S", "--needed", "--noconfirm", package],
            Self::Zypper => &[
                "zypper",
                "--non-interactive",
                "install",
                "--auto-agree-with-licenses",
                package,
            ],
            Self::RpmOstree => &["rpm-ostree", "install", "--idempotent", package],
            Self::Nix => {
                nix_ref = format!("nixpkgs#{package}");
                &[
                    "nix",
                    "--extra-experimental-features",
                    "nix-command flakes",
                    "profile",
                    "install",
                    &nix_ref,
                ]
            }
        };
        parts.iter().map(|&s| s.to_owned()).collect()
    }

    /// Preference rank (lower is offered first; ties keep detection order). On
    /// image-based systems Flatpak leads.
    #[must_use]
    pub const fn rank(self, immutable: bool) -> u8 {
        match self {
            Self::Flatpak if immutable => 0,
            Self::Winget => 0,
            Self::Scoop | Self::Apt | Self::Dnf | Self::Pacman | Self::Zypper => 1,
            Self::Choco | Self::Flatpak => 2,
            Self::Brew => 3,
            Self::Nix => 4,
            Self::RpmOstree => 5,
        }
    }
}

impl fmt::Display for Manager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Winget => "winget",
            Self::Scoop => "Scoop",
            Self::Choco => "Chocolatey",
            Self::Brew => "Homebrew",
            Self::Flatpak => "Flatpak",
            Self::Apt => "APT",
            Self::Dnf => "DNF",
            Self::Pacman => "pacman",
            Self::Zypper => "zypper",
            Self::RpmOstree => "rpm-ostree",
            Self::Nix => "Nix",
        })
    }
}
