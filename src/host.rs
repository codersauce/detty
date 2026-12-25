//! Where this program runs: system, container, kind of machine and name.

use crate::{
    environment::plain_text,
    fact::{
        Certainty::{Certain, Hint, Likely},
        Claims, Fact, Source,
    },
    private::Private,
    report::{Container, Host, Machine},
    system::{Platform, System},
};

/// The first PID namespace of a Linux kernel always has this number
/// (`PROC_PID_INIT_INO`).
const FIRST_PID_NAMESPACE: &str = "pid:[4026531836]";

/// Products that `/sys/class/dmi/id` shows inside virtual machines.
const VIRTUAL_PRODUCTS: &[(&str, &str)] = &[
    ("QEMU", "QEMU"),
    ("KVM", "KVM"),
    ("VMware", "VMware"),
    ("VirtualBox", "VirtualBox"),
    ("Parallels", "Parallels"),
    ("Apple Virtualization", "Apple Virtualization"),
    ("Google Compute Engine", "Google Compute Engine"),
    ("Amazon EC2", "Amazon EC2"),
    ("Microsoft Corporation Virtual Machine", "Hyper-V"),
    ("Bochs", "Bochs"),
];

pub(crate) fn detect(system: &impl System) -> Host {
    let name = system.host_name().map_or_else(
        || Claims::new().decide("the system gave no name"),
        |name| {
            Fact::known(
                Private::new(name),
                Certain,
                Source::System,
                "the kernel's host name",
            )
        },
    );
    let wsl = wsl(system);
    Host {
        platform: system.platform(),
        name,
        container: container(system, wsl.is_some()),
        machine: wsl.unwrap_or_else(|| machine(system)),
    }
}

/// The answer if this is WSL. Microsoft's kernel names itself, and a container inside WSL
/// sees the same kernel. A kernel that the user has built may not, but WSL still makes its
/// folder and sets its variables. `sudo` removes the variables.
fn wsl(system: &impl System) -> Option<Fact<Machine>> {
    if system.platform() != Platform::Linux {
        return None;
    }
    let is_microsoft = system
        .read_file("/proc/sys/kernel/osrelease")
        .is_some_and(|release| release.to_ascii_lowercase().contains("microsoft"));
    if is_microsoft {
        return Some(Fact::known(
            Machine::Wsl,
            Certain,
            Source::System,
            "the kernel release names Microsoft",
        ));
    }
    if system.path_exists("/run/WSL") {
        return Some(Fact::known(
            Machine::Wsl,
            Likely,
            Source::System,
            "/run/WSL exists",
        ));
    }
    let is_set = |name: &&str| system.variable(name).is_some_and(|value| !value.is_empty());
    let variable = ["WSL_DISTRO_NAME", "WSL_INTEROP"]
        .into_iter()
        .find(is_set)?;
    Some(Fact::known(
        Machine::Wsl,
        Likely,
        Source::Environment,
        format!("{variable} is set"),
    ))
}

fn container(system: &impl System, wsl: bool) -> Fact<Container> {
    let mut claims = Claims::new();
    match system.platform() {
        Platform::Linux => {}
        Platform::MacOs => {
            return Fact::known(
                Container::None,
                Certain,
                Source::System,
                "macOS has no containers; those of Docker and others run Linux",
            );
        }
        Platform::Windows => {
            return claims.not_asked("detty doesn't look for containers on Windows yet");
        }
        Platform::Other => return claims.decide("this system isn't supported yet"),
    }

    // Kubernetes is the most specific answer, whatever the runtime is.
    let kubernetes = system.variable("KUBERNETES_SERVICE_HOST").is_some();
    if kubernetes {
        claims.claim(
            Container::Kubernetes,
            Likely,
            Source::Environment,
            "KUBERNETES_SERVICE_HOST is set",
        );
    }
    for (path, kind) in [
        ("/.dockerenv", Container::Docker),
        ("/run/.containerenv", Container::Podman),
    ] {
        if system.path_exists(path) {
            let observation = format!("{path} exists");
            if kubernetes {
                claims.note(Source::System, observation);
            } else {
                claims.claim(kind, Likely, Source::System, observation);
            }
        }
    }
    // systemd passes the name on that the container manager gave to process 1.
    if let Some(name) = system
        .read_file("/run/systemd/container")
        .and_then(|name| plain_text(&name))
    {
        claims.claim(
            named_container(name),
            Certain,
            Source::System,
            "systemd names the container manager",
        );
    }
    if let Some(name) = system
        .variable("container")
        .and_then(|name| plain_text(&name))
    {
        claims.claim(
            named_container(name),
            Hint,
            Source::Environment,
            "the variable `container` is set",
        );
    }

    match system.read_link("/proc/self/ns/pid") {
        Some(namespace) if namespace == FIRST_PID_NAMESPACE => {
            let observation = "this process is in the kernel's first PID namespace";
            if claims.is_undecided() {
                claims.claim(Container::None, Likely, Source::System, observation);
            } else {
                claims.note(Source::System, observation);
            }
        }
        // Every WSL distribution has its own namespace, without a container.
        Some(_) if wsl => claims.note(
            Source::System,
            "this process has its own PID namespace, which is normal in WSL",
        ),
        Some(_) => {
            let observation = "this process has its own PID namespace";
            if claims.is_undecided() {
                claims.claim(Container::Unnamed, Likely, Source::System, observation);
            } else {
                claims.note(Source::System, observation);
            }
        }
        None => {}
    }
    claims.decide("no sign of a container, but nothing rules it out")
}

/// The names that container managers use for themselves.
fn named_container(name: String) -> Container {
    match name.as_str() {
        "docker" => Container::Docker,
        "podman" => Container::Podman,
        // The value some managers use when they don't give a name.
        "oci" => Container::Unnamed,
        _ => Container::Other(name),
    }
}

/// What kind of machine this is, if it isn't WSL.
fn machine(system: &impl System) -> Fact<Machine> {
    let mut claims = Claims::new();
    if system.platform() == Platform::Windows {
        return claims.not_asked("detty doesn't look for virtual machines on Windows yet");
    }
    if let Some(virtual_machine) = system.kernel_reports_virtual_machine() {
        let (machine, observation) = if virtual_machine {
            (Machine::Virtual(None), "the kernel reports a hypervisor")
        } else {
            (Machine::Physical, "the kernel reports no hypervisor")
        };
        return Fact::known(machine, Certain, Source::System, observation);
    }

    let read = |file: &str| {
        system
            .read_file(&format!("/sys/class/dmi/id/{file}"))
            .unwrap_or_default()
    };
    let product = format!(
        "{} {}",
        read("sys_vendor").trim(),
        read("product_name").trim()
    );
    let known_product = VIRTUAL_PRODUCTS
        .iter()
        .find(|(text, _)| product.contains(text));
    if let Some((_, name)) = known_product {
        claims.claim(
            Machine::Virtual(Some((*name).into())),
            Certain,
            Source::System,
            "the firmware names a virtual machine",
        );
    }
    if let Some(processor) = system.read_file("/proc/cpuinfo") {
        let mut flags = processor
            .lines()
            .filter(|line| line.starts_with("flags"))
            .peekable();
        // Only x86 has this flag, so without a list of flags it means nothing.
        if flags.peek().is_some() {
            let hypervisor =
                flags.any(|line| line.split_whitespace().any(|flag| flag == "hypervisor"));
            match (hypervisor, known_product.is_some()) {
                (true, true) => {
                    claims.note(Source::System, "the processor reports a hypervisor");
                }
                (true, false) => claims.claim(
                    Machine::Virtual(None),
                    Certain,
                    Source::System,
                    "the processor reports a hypervisor",
                ),
                (false, _) => claims.claim(
                    Machine::Physical,
                    Likely,
                    Source::System,
                    "the processor reports no hypervisor",
                ),
            }
        }
    }
    claims.decide("no sign of a virtual machine, but nothing rules it out")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fact::Answer;

    const OTHER_NAMESPACE: &str = "pid:[4026532999]";

    fn container_of(system: &FakeSystem) -> Fact<Container> {
        detect(system).container
    }

    use crate::system::FakeSystem;

    #[test]
    fn a_plain_linux_has_no_container() {
        let system = FakeSystem::linux().link("/proc/self/ns/pid", FIRST_PID_NAMESPACE);
        let fact = container_of(&system);
        assert_eq!(fact.value(), Some(&Container::None));
        assert_eq!(fact.certainty(), Some(Likely));
    }

    #[test]
    fn no_sign_of_a_container_is_unknown_not_none() {
        assert!(matches!(
            container_of(&FakeSystem::linux()).answer(),
            Answer::Unknown { .. }
        ));
    }

    #[test]
    fn containers_are_named_when_they_can_be() {
        let docker = FakeSystem::linux()
            .file("/.dockerenv", "")
            .link("/proc/self/ns/pid", OTHER_NAMESPACE);
        assert_eq!(container_of(&docker).value(), Some(&Container::Docker));

        let kubernetes = docker.variable("KUBERNETES_SERVICE_HOST", "203.0.113.1");
        assert_eq!(
            container_of(&kubernetes).value(),
            Some(&Container::Kubernetes)
        );

        let nspawn = FakeSystem::linux().file("/run/systemd/container", "systemd-nspawn\n");
        assert_eq!(
            container_of(&nspawn).value(),
            Some(&Container::Other("systemd-nspawn".into()))
        );

        let unnamed = FakeSystem::linux().link("/proc/self/ns/pid", OTHER_NAMESPACE);
        assert_eq!(container_of(&unnamed).value(), Some(&Container::Unnamed));
    }

    #[test]
    fn a_container_that_shares_the_namespace_is_still_one() {
        let system = FakeSystem::linux()
            .file("/.dockerenv", "")
            .link("/proc/self/ns/pid", FIRST_PID_NAMESPACE);
        assert_eq!(container_of(&system).value(), Some(&Container::Docker));
    }

    #[test]
    fn wsl_is_its_own_kind_of_machine_and_not_a_container() {
        let system = FakeSystem::linux()
            .file(
                "/proc/sys/kernel/osrelease",
                "6.6.87.2-microsoft-standard-WSL2\n",
            )
            .link("/proc/self/ns/pid", OTHER_NAMESPACE);
        let host = detect(&system);
        assert_eq!(host.machine.value(), Some(&Machine::Wsl));
        assert_eq!(host.machine.certainty(), Some(Certain));
        assert_eq!(host.container.value(), None);
    }

    #[test]
    fn wsl_with_another_kernel_is_known_by_its_folder_and_variables() {
        let linux = || {
            FakeSystem::linux()
                .file("/proc/sys/kernel/osrelease", "6.12.1-custom\n")
                .file("/proc/cpuinfo", "flags : fpu hypervisor\n")
                .link("/proc/self/ns/pid", OTHER_NAMESPACE)
        };
        for name in ["WSL_DISTRO_NAME", "WSL_INTEROP"] {
            let host = detect(&linux().variable(name, "example"));
            assert_eq!(host.machine.value(), Some(&Machine::Wsl));
            assert_eq!(host.machine.certainty(), Some(Likely));
            assert_eq!(host.container.value(), None);
        }
        // As with sudo, which removes them.
        let folder = detect(&linux().file("/run/WSL", ""));
        assert_eq!(folder.machine.value(), Some(&Machine::Wsl));
        assert_eq!(folder.machine.certainty(), Some(Likely));
        assert_eq!(folder.container.value(), None);
        let empty = detect(&linux().variable("WSL_DISTRO_NAME", ""));
        assert_eq!(empty.machine.value(), Some(&Machine::Virtual(None)));
        // A program of Windows that is started from WSL can inherit them.
        let windows = detect(&FakeSystem::windows().variable("WSL_DISTRO_NAME", "example"));
        assert_eq!(windows.machine.value(), None);
    }

    #[test]
    fn virtual_machines_are_told_by_firmware_or_processor() {
        let firmware = FakeSystem::linux()
            .file("/sys/class/dmi/id/sys_vendor", "QEMU\n")
            .file(
                "/sys/class/dmi/id/product_name",
                "Standard PC (Q35 + ICH9, 2009)\n",
            )
            .file("/proc/cpuinfo", "flags\t\t: fpu hypervisor sse\n");
        assert_eq!(
            detect(&firmware).machine.value(),
            Some(&Machine::Virtual(Some("QEMU".into())))
        );

        let processor =
            |flags: &str| detect(&FakeSystem::linux().file("/proc/cpuinfo", flags)).machine;
        assert_eq!(
            processor("flags : fpu hypervisor\n").value(),
            Some(&Machine::Virtual(None))
        );
        assert_eq!(
            processor("flags : fpu sse\n").value(),
            Some(&Machine::Physical)
        );
        assert_eq!(processor("Features : fp asimd\n").value(), None);
    }

    #[test]
    fn a_mac_answers_through_its_kernel() {
        let host = detect(&FakeSystem::mac().virtual_machine(true));
        assert_eq!(host.machine.value(), Some(&Machine::Virtual(None)));
        assert_eq!(host.container.value(), Some(&Container::None));
    }
}
