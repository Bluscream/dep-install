//! Running an [`InstallPlan`].

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::InstallPlan;

/// How to get root rights on Linux/macOS when a plan needs them. Windows always uses UAC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Elevation {
    /// Graphical prompt through `pkexec`. For GUI apps.
    Gui,
    /// `sudo` in the inherited terminal. For CLI apps.
    Terminal,
}

/// Why an install could not run or failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// The plan needs root but there is no way to ask for it (no `pkexec` / `sudo`).
    NoElevation,
    /// The installer program was not found where it is allowed to be run from.
    ProgramNotFound(String),
    /// The user declined the administrator prompt.
    Cancelled,
    /// The command could not be started.
    Spawn(std::io::Error),
    /// The command ran and failed. Output is empty for elevated Windows runs, which
    /// cannot be captured.
    Failed(Output),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoElevation => f.write_str("no way to run the installer as administrator"),
            Self::ProgramNotFound(p) => write!(f, "installer program not found: {p}"),
            Self::Cancelled => f.write_str("the administrator prompt was declined"),
            Self::Spawn(e) => write!(f, "could not start the installer: {e}"),
            Self::Failed(out) => {
                let err = String::from_utf8_lossy(&out.stderr);
                let text = if err.trim().is_empty() {
                    String::from_utf8_lossy(&out.stdout)
                } else {
                    err
                };
                write!(f, "installer failed ({}): {}", out.status, text.trim())
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Spawn(e) => Some(e),
            _ => None,
        }
    }
}

/// Printed by the elevation script when UAC is declined (Win32 `ERROR_CANCELLED`, 1223,
/// anywhere in the exception chain). A marker, not an exit code, so an installer that
/// itself exits 1223 is not mistaken for a declined prompt.
const CANCELLED_MARKER: &str = "__DEP_INSTALL_UAC_DECLINED__";

/// Programs that need elevation on Windows, at their fixed install location (never a
/// user-writable `PATH` entry, which would get the UAC prompt).
fn windows_elevated_program(name: &str) -> Result<PathBuf, Error> {
    let known = match name {
        "choco" => std::env::var_os("ProgramData")
            .map(|d| PathBuf::from(d).join(r"chocolatey\bin\choco.exe")),
        _ => None,
    };
    known
        .filter(|p| p.is_file())
        .ok_or_else(|| Error::ProgramNotFound(name.to_owned()))
}

/// Where root-run programs may come from: never a user-writable `PATH` entry.
const SYSTEM_DIRS: &[&str] = &["/usr/bin", "/usr/sbin", "/bin", "/sbin"];

fn system_program(name: &str) -> Result<PathBuf, Error> {
    SYSTEM_DIRS
        .iter()
        .map(|d| Path::new(d).join(name))
        .find(|p| p.is_file())
        .ok_or_else(|| Error::ProgramNotFound(name.to_owned()))
}

fn powershell() -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(
        || PathBuf::from("powershell.exe"),
        |root| PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    )
}

/// Single-quoted PowerShell string literal.
fn ps_quote(s: &str) -> String {
    // PowerShell also treats the typographic quotes U+2018–U+201B as single quotes.
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        if matches!(c, '\'' | '\u{2018}'..='\u{201B}') {
            out.push(c);
        }
        out.push(c);
    }
    out.push('\'');
    out
}

impl InstallPlan {
    /// The command to run, elevation wrapper included.
    ///
    /// # Errors
    /// [`Error::ProgramNotFound`] or [`Error::NoElevation`].
    pub fn command(&self, elevation: Elevation) -> Result<Command, Error> {
        let (program, args) = self
            .argv
            .split_first()
            .ok_or_else(|| Error::ProgramNotFound(String::new()))?;
        if !self.needs_elevation {
            // Resolve first: on Windows this finds `.cmd` shims (Scoop), which std runs
            // through cmd.exe with safe escaping.
            let path =
                which::which(program).map_err(|_| Error::ProgramNotFound(program.clone()))?;
            let mut cmd = Command::new(path);
            cmd.args(args);
            return Ok(cmd);
        }
        if cfg!(windows) {
            let path = windows_elevated_program(program)?;
            // Every token is a fixed flag or a validated package id (no spaces or quotes),
            // so joining with spaces is unambiguous.
            let script = format!(
                "$ErrorActionPreference = 'Stop'; try {{ $p = Start-Process -FilePath {} -ArgumentList {} \
                 -Verb RunAs -Wait -PassThru -WindowStyle Hidden; exit $p.ExitCode }} catch {{ \
                 $e = $_.Exception; while ($e) {{ if ($e.NativeErrorCode -eq 1223) {{ \
                 Write-Output '{CANCELLED_MARKER}'; exit 1 }}; $e = $e.InnerException }}; \
                 [Console]::Error.WriteLine($_.ToString()); exit 1 }}",
                ps_quote(&path.to_string_lossy()),
                ps_quote(&args.join(" ")),
            );
            let mut cmd = Command::new(powershell());
            cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
            return Ok(cmd);
        }
        let wrapper = match elevation {
            Elevation::Gui => system_program("pkexec"),
            Elevation::Terminal => system_program("sudo"),
        }
        .map_err(|_| Error::NoElevation)?;
        let mut cmd = Command::new(wrapper);
        cmd.arg(system_program(program)?).args(args);
        Ok(cmd)
    }

    /// Runs the plan and waits. Output is captured (show it to the user on failure).
    /// Re-check the dependency afterwards: some managers exit non-zero when it was
    /// already installed.
    ///
    /// # Errors
    /// See [`Error`].
    pub fn run(&self, elevation: Elevation) -> Result<Output, Error> {
        let mut cmd = self.command(elevation)?;
        hide_console(&mut cmd);
        let out = cmd.output().map_err(Error::Spawn)?;
        let declined = cfg!(windows)
            && self.needs_elevation
            && String::from_utf8_lossy(&out.stdout).contains(CANCELLED_MARKER);
        match out.status.code() {
            Some(0) => Ok(out),
            _ if declined => Err(Error::Cancelled),
            // pkexec: 126 = authentication dialog dismissed.
            Some(126) if !cfg!(windows) && self.needs_elevation && elevation == Elevation::Gui => {
                Err(Error::Cancelled)
            }
            _ => Err(Error::Failed(out)),
        }
    }
}

#[cfg(windows)]
fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_: &mut Command) {}
