//! Prints this machine's install options for a package, without installing anything.
//!
//! `cargo run --example plan` (`OpenRGB`), or `cargo run --example plan -- <id per manager>`.

use dep_install::{Dependency, Elevation, Host, Manager, Probe};

fn main() {
    let id: &'static str = std::env::args()
        .nth(1)
        .map_or("openrgb", |s| Box::leak(s.into_boxed_str()));
    let packages: &'static [(Manager, &'static str)] = Box::leak(
        Manager::ALL
            .iter()
            .map(|&m| {
                (
                    m,
                    if m == Manager::Winget && id == "openrgb" {
                        "OpenRGB.OpenRGB"
                    } else {
                        id
                    },
                )
            })
            .collect(),
    );
    let dep = Dependency {
        name: id,
        probes: &[Probe::Custom(|| false)],
        packages,
        url: None,
        post_install: None,
    };
    let host = Host::detect();
    println!(
        "os {:?}, immutable {}, managers {:?}",
        host.os(),
        host.immutable(),
        host.managers()
    );
    for plan in dep.plan(&host) {
        let resolved = plan
            .command(Elevation::Gui)
            .map_or_else(|e| format!("<{e}>"), |c| format!("{c:?}"));
        println!(
            "{:>10}: {}\n            runs {resolved}",
            plan.manager(),
            plan.display()
        );
    }
}
