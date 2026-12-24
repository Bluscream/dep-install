#![doc = include_str!("../README.md")]
//!
//! ## Flow
//! 1. [`Dependency::is_installed`]: done if it is.
//! 2. [`Dependency::plan`] against [`Host::detect`]: one [`InstallPlan`] per package manager
//!    present on this machine that knows the package, best first. Pure; nothing runs.
//! 3. Show the user the plans ([`InstallPlan::display`]), the download page and Cancel.
//! 4. [`InstallPlan::run`] the chosen one (blocking; output captured), then check again.
//! 5. Optionally start it with [`Dependency::launch_command`].

mod manager;
mod run;

use std::path::{Path, PathBuf};
use std::process::Command;

pub use manager::{Manager, Os, valid_package_id};
pub use run::{Elevation, Error};

/// How to tell whether a dependency is already present. Any matching probe counts.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum Probe {
    /// An executable name looked up on `PATH`.
    Binary(&'static str),
    /// A literal absolute file path.
    Path(&'static str),
    /// A file relative to the directory named by an environment variable, e.g.
    /// `("ProgramFiles", "OpenRGB/OpenRGB.exe")`.
    Env(&'static str, &'static str),
    /// An installed Flatpak application id, e.g. `"org.openrgb.OpenRGB"`.
    Flatpak(&'static str),
    /// Anything else (a running service, a port that answers, a registry key …).
    Custom(fn() -> bool),
}

impl Probe {
    /// Whether the probe finds the dependency.
    #[must_use]
    pub fn matches(&self) -> bool {
        match *self {
            Self::Flatpak(id) => flatpak_installed(id),
            Self::Custom(check) => check(),
            _ => self.path().is_some(),
        }
    }

    /// The file this probe found, for probes that look for one.
    #[must_use]
    pub fn path(&self) -> Option<PathBuf> {
        match *self {
            Self::Binary(name) => which::which(name).ok(),
            Self::Path(path) => Some(PathBuf::from(path)).filter(|p| p.is_file()),
            Self::Env(var, rel) => std::env::var_os(var)
                .map(|dir| PathBuf::from(dir).join(rel))
                .filter(|p| p.is_file()),
            Self::Flatpak(_) | Self::Custom(_) => None,
        }
    }

    /// A command that starts what this probe found, if it can start anything.
    #[must_use]
    pub fn launch_command(&self) -> Option<Command> {
        match *self {
            Self::Flatpak(id) if flatpak_installed(id) => {
                let mut cmd = Command::new(which::which("flatpak").ok()?);
                cmd.args(["run", id]);
                Some(cmd)
            }
            _ => self.path().map(Command::new),
        }
    }
}

fn flatpak_installed(id: &str) -> bool {
    valid_package_id(id)
        && which::which("flatpak").is_ok_and(|f| {
            Command::new(f)
                .args(["info", id])
                .output()
                .is_ok_and(|o| o.status.success())
        })
}

/// Opens an `http`/`https` URL in the default browser, without waiting.
///
/// # Errors
/// [`std::io::ErrorKind::InvalidInput`] for other URLs, or when the opener cannot start.
pub fn open_url(url: &str) -> std::io::Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "only http(s) URLs are opened",
        ));
    }
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    cmd.spawn().map(drop)
}

/// An external program the app wants.
#[derive(Debug, Clone, Copy)]
pub struct Dependency {
    /// Human name, e.g. `"OpenRGB"`.
    pub name: &'static str,
    /// Ways to find it; any match means installed.
    pub probes: &'static [Probe],
    /// Package id per manager. Managers missing here are never offered; ids failing
    /// [`valid_package_id`] are ignored.
    pub packages: &'static [(Manager, &'static str)],
    /// Download page offered as the manual option.
    pub url: Option<&'static str>,
    /// Shown after a successful install, e.g. a reminder to enable a server option.
    pub post_install: Option<&'static str>,
}

impl Dependency {
    /// Whether any probe finds it.
    #[must_use]
    pub fn is_installed(&self) -> bool {
        self.probes.iter().any(Probe::matches)
    }

    /// A command that starts it, from the first probe that can (without arguments).
    #[must_use]
    pub fn launch_command(&self) -> Option<Command> {
        self.probes.iter().find_map(Probe::launch_command)
    }

    /// Install options on `host`, best first.
    #[must_use]
    pub fn plan(&self, host: &Host) -> Vec<InstallPlan> {
        let mut plans: Vec<InstallPlan> = host
            .managers()
            .into_iter()
            .filter_map(|m| {
                let (_, package) = self
                    .packages
                    .iter()
                    .find(|(pm, id)| *pm == m && valid_package_id(id))?;
                Some(InstallPlan {
                    manager: m,
                    argv: m.install_argv(package),
                    needs_elevation: m.needs_elevation(),
                    needs_reboot: m.needs_reboot(),
                })
            })
            .collect();
        plans.sort_by_key(|p| p.manager.rank(host.immutable));
        plans
    }
}

/// What this machine offers. [`Host::detect`] in apps, [`Host::new`] in tests.
#[derive(Debug, Clone)]
pub struct Host {
    os: Os,
    immutable: bool,
    present: Vec<Manager>,
}

impl Host {
    /// A host described by hand: OS, whether it is image-based (ostree), and the
    /// managers found on it.
    #[must_use]
    pub fn new(os: Os, immutable: bool, present: Vec<Manager>) -> Self {
        Self {
            os,
            immutable,
            present,
        }
    }

    /// Detects the OS, image-based Linux (`/run/ostree-booted`) and the managers on `PATH`.
    #[must_use]
    pub fn detect() -> Self {
        let os = Os::current();
        let present = Manager::ALL
            .iter()
            .copied()
            .filter(|m| m.supports(os) && which::which(m.binary()).is_ok())
            .collect();
        Self::new(os, Path::new("/run/ostree-booted").exists(), present)
    }

    /// Operating system family.
    #[must_use]
    pub const fn os(&self) -> Os {
        self.os
    }

    /// Image-based Linux (Fedora Atomic, Bazzite, Silverblue …).
    #[must_use]
    pub const fn immutable(&self) -> bool {
        self.immutable
    }

    /// Usable managers. On an image-based host the distribution's own manager is present
    /// but cannot install, so it is dropped; elsewhere rpm-ostree is dropped.
    #[must_use]
    pub fn managers(&self) -> Vec<Manager> {
        self.present
            .iter()
            .copied()
            .filter(|m| m.supports(self.os))
            .filter(|m| !(self.immutable && m.is_system()))
            .filter(|m| self.immutable || *m != Manager::RpmOstree)
            .collect()
    }
}

/// One way to install a dependency, made by [`Dependency::plan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPlan {
    manager: Manager,
    argv: Vec<String>,
    needs_elevation: bool,
    needs_reboot: bool,
}

impl InstallPlan {
    /// The manager that installs it.
    #[must_use]
    pub const fn manager(&self) -> Manager {
        self.manager
    }

    /// Command line, program first, without any elevation wrapper.
    #[must_use]
    pub fn argv(&self) -> &[String] {
        &self.argv
    }

    /// Must run as administrator / root ([`InstallPlan::run`] asks for it).
    #[must_use]
    pub const fn needs_elevation(&self) -> bool {
        self.needs_elevation
    }

    /// Usable only after a reboot.
    #[must_use]
    pub const fn needs_reboot(&self) -> bool {
        self.needs_reboot
    }

    /// The command roughly as a user would type it, for showing before running.
    #[must_use]
    pub fn display(&self) -> String {
        let cmd = self
            .argv
            .iter()
            .map(|a| {
                if a.contains(' ') {
                    format!("\"{a}\"")
                } else {
                    a.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        if self.needs_elevation && cfg!(unix) {
            format!("sudo {cmd}")
        } else {
            cmd
        }
    }
}

#[cfg(test)]
mod tests;
