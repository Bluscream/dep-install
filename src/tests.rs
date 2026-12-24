use super::*;

const OPENRGB: Dependency = Dependency {
    name: "OpenRGB",
    probes: &[Probe::Custom(|| false)],
    packages: &[
        (Manager::Winget, "OpenRGB.OpenRGB"),
        (Manager::Flatpak, "org.openrgb.OpenRGB"),
        (Manager::Apt, "openrgb"),
        (Manager::Dnf, "openrgb"),
        (Manager::RpmOstree, "openrgb"),
        (Manager::Brew, "bad id; rm -rf /"),
    ],
    url: Some("https://openrgb.org/releases.html"),
    post_install: None,
};

fn managers(plans: &[InstallPlan]) -> Vec<Manager> {
    plans.iter().map(InstallPlan::manager).collect()
}

#[test]
fn windows_offers_only_windows_managers_it_has_packages_for() {
    let host = Host::new(
        Os::Windows,
        false,
        vec![Manager::Scoop, Manager::Winget, Manager::Apt],
    );
    let plans = OPENRGB.plan(&host);
    assert_eq!(managers(&plans), [Manager::Winget]);
    assert!(!plans[0].needs_elevation());
    assert_eq!(
        plans[0].argv()[..5],
        ["winget", "install", "--exact", "--id", "OpenRGB.OpenRGB"]
    );
}

#[test]
fn mutable_linux_prefers_distro_manager_and_hides_rpm_ostree() {
    let host = Host::new(
        Os::Linux,
        false,
        vec![Manager::Flatpak, Manager::Dnf, Manager::RpmOstree],
    );
    let plans = OPENRGB.plan(&host);
    assert_eq!(managers(&plans), [Manager::Dnf, Manager::Flatpak]);
    assert!(plans[0].needs_elevation());
    let expected = if cfg!(unix) {
        "sudo dnf install -y openrgb"
    } else {
        "dnf install -y openrgb"
    };
    assert_eq!(plans[0].display(), expected);
}

#[test]
fn immutable_linux_prefers_flatpak_and_drops_dnf() {
    let host = Host::new(
        Os::Linux,
        true,
        vec![Manager::Dnf, Manager::RpmOstree, Manager::Flatpak],
    );
    let plans = OPENRGB.plan(&host);
    assert_eq!(managers(&plans), [Manager::Flatpak, Manager::RpmOstree]);
    assert!(plans[1].needs_reboot());
    assert!(!plans[1].needs_elevation());
}

#[test]
fn invalid_package_ids_are_never_offered() {
    let host = Host::new(Os::MacOs, false, vec![Manager::Brew]);
    assert_eq!(OPENRGB.plan(&host), []);
    assert!(valid_package_id("org.openrgb.OpenRGB"));
    assert!(valid_package_id("python3.12+extra@1:2/x"));
    for bad in [
        "",
        "-rf",
        "/force",
        "./x.deb",
        "https://e.com/x.rpm",
        "a b",
        "a;b",
        "a&b",
        "a|b",
        "a'b",
        "a\"b",
        "$(x)",
        "a`b",
        "a%b",
    ] {
        assert!(!valid_package_id(bad), "{bad:?}");
    }
}

#[test]
fn apt_refreshes_the_index_first() {
    let argv = Manager::Apt.install_argv("openrgb");
    assert_eq!(argv[..2], ["sh", "-c"]);
    let script = &argv[2];
    assert!(script.starts_with("PATH=/usr/sbin:/usr/bin:/sbin:/bin; export PATH;"));
    assert!(
        script
            .ends_with("apt-get update; DEBIAN_FRONTEND=noninteractive apt-get install -y openrgb")
    );
}

#[test]
fn nix_enables_flakes() {
    let argv = Manager::Nix.install_argv("openrgb");
    assert_eq!(
        argv[1..3],
        ["--extra-experimental-features", "nix-command flakes"]
    );
    assert_eq!(argv.last().map(String::as_str), Some("nixpkgs#openrgb"));
}

#[test]
fn probes() {
    assert!(!OPENRGB.is_installed());
    assert!(Probe::Custom(|| true).matches());
    assert!(!Probe::Binary("definitely-not-a-real-binary-xyz").matches());
    assert!(!Probe::Env("DEP_INSTALL_UNSET_VAR", "x").matches());
    assert!(!Probe::Flatpak("bad id").matches());
    assert!(Probe::Custom(|| true).launch_command().is_none());
}

#[test]
fn open_url_rejects_non_http() {
    for url in [
        "file:///etc/passwd",
        "C:\\Windows\\notepad.exe",
        "javascript:alert(1)",
    ] {
        assert_eq!(
            open_url(url).map_err(|e| e.kind()),
            Err(std::io::ErrorKind::InvalidInput)
        );
    }
}

#[test]
fn every_manager_has_consistent_metadata() {
    for &m in Manager::ALL {
        let argv = m.install_argv("pkg");
        let shell = argv[0] == "sh";
        assert!(shell || argv[0] == m.binary(), "{m}");
        assert!(argv.iter().any(|a| a.contains("pkg")), "{m}");
        assert!(!m.is_system() || m.needs_elevation(), "{m}");
    }
}
