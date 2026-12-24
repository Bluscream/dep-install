# dep-install

Detect a missing external program and offer the user ways to install it: through whichever
package managers this machine has, or a download page.

- **11 managers:** winget, Scoop, Chocolatey, Homebrew, Flatpak, APT, DNF, pacman, zypper,
  rpm-ostree, Nix.
- **Immutable-aware:** on ostree systems (Bazzite, Silverblue …) dnf/apt are hidden, Flatpak is
  preferred and rpm-ostree is flagged as needing a reboot.
- **Plan, then run:** `plan()` is pure (show the exact command, test without side effects);
  `run()` executes the one the user chose, elevating via UAC, `pkexec` or `sudo` only when needed.
  A declined prompt is reported as `Error::Cancelled`.
- **Safe by construction:** package ids are validated, root-run programs come only from system
  directories (never a user-writable `PATH` entry), elevated Windows arguments are quoted.
- **Start it afterwards:** `launch_command()` works for plain executables and Flatpaks.
- **UI-agnostic:** works for GUI (Tauri, egui …) and CLI apps alike.
- Only dependency: [`which`](https://crates.io/crates/which).

```rust,no_run
use dep_install::{Dependency, Elevation, Host, Manager, Probe};

const OPENRGB: Dependency = Dependency {
    name: "OpenRGB",
    probes: &[
        Probe::Binary("openrgb"),
        Probe::Env("ProgramFiles", "OpenRGB/OpenRGB.exe"),
        Probe::Flatpak("org.openrgb.OpenRGB"),
    ],
    packages: &[
        (Manager::Winget, "OpenRGB.OpenRGB"),
        (Manager::Flatpak, "org.openrgb.OpenRGB"),
        (Manager::Apt, "openrgb"),
        (Manager::Dnf, "openrgb"),
        (Manager::Pacman, "openrgb"),
    ],
    url: Some("https://openrgb.org/releases.html"),
    post_install: None,
};

if !OPENRGB.is_installed() {
    let plans = OPENRGB.plan(&Host::detect());
    for p in &plans {
        println!("{}: {}", p.manager(), p.display());
    }
    // …let the user pick one, the download page, or cancel…
    if let Some(choice) = plans.first() {
        choice.run(Elevation::Terminal)?;
    }
}
# Ok::<(), dep_install::Error>(())
```

## Why not an existing crate

At the time of writing: `krypt-pkg` (close design, but no flatpak/nix/zypper/rpm-ostree, frequent
breaking changes), `rspk-managers` (broad but large and async), `upt` (mainly a CLI), `pacaptr`
(GPL-3.0). None handles immutable distros or a manual-download fallback.

## License

MIT
