//! The installation as a list of steps, built without touching the system.

use crate::boot;
use crate::config::{Channel, Config, Encryption, Esp, Loader};
use crate::packages::{PACKAGES, SERVER, SIGNED};

/// Where the new system is mounted while it is installed.
pub(crate) const TARGET: &str = "/mnt";
/// The name of the opened LUKS volume.
pub(crate) const MAPPING: &str = "root";
/// The live system's copy of the TessOS repository, and where the installed system keeps its own.
pub(crate) const LIVE_REPO: &str = "/usr/share/tessos/repo";
const REPO: &str = "/var/lib/tessos/repo";
/// Where TessOS releases its packages (`cargo xtask release`).
const RELEASES: &str = "https://github.com/thomasgoossen04/TessOS/releases/download/repo";
const NIGHTLY: &str = "https://github.com/thomasgoossen04/TessOS/releases/download/nightly";
/// Puts the server `$1` ahead of the copy in `$2` in the
/// pacman configuration `$3`. With the public key of a development build in `$4`, only if the server
/// has the database: such a build may come before any release, and pacman fails on the copy as well
/// after a server that answers with an error.
const ADD_RELEASES: &str = r#"if [ ! -e "$4/tessos-dev.gpg" ] || curl -sfL --max-time 20 -o /dev/null "$1/tessos.db"; then
    sed -i "\|^Server = file://$2\$|i Server = $1" "$3"
fi"#;

/// The part of the progress bar, in percent, that installing the packages takes.
pub(crate) const PACKAGES_FROM: u8 = 8;
pub(crate) const PACKAGES_TO: u8 = 75;

/// The model store of `tess-models`.
const MODELS: &str = "/var/lib/tessos/models";

/// Subvolumes of the btrfs volume and where they are mounted. Only `@` is in a root snapshot, so
/// rolling it back keeps home folders, logs, the package cache and the AI models.
const SUBVOLUMES: [(&str, &str); 6] = [
    ("@", "/"),
    ("@home", "/home"),
    ("@snapshots", "/.snapshots"),
    ("@log", "/var/log"),
    ("@cache", "/var/cache"),
    ("@models", MODELS),
];

/// The packages that only starting with GRUB needs.
const GRUB: &[&str] = &["grub", "grub-btrfs"];

const SERVICES: &[&str] = &[
    "bluetooth.service",
    "earlyoom.service",
    "greetd.service",
    "grub-btrfsd.service",
    "iwd.service",
    "power-profiles-daemon.service",
    "snapper-cleanup.timer",
    "systemd-networkd.service",
    "systemd-resolved.service",
    "systemd-timesyncd.service",
    "tess-models.service",
];

/// The identifiers of the new filesystems, chosen before they are made.
#[derive(Debug, Clone)]
pub(crate) struct Ids {
    pub luks: String,
    pub btrfs: String,
    /// Eight hex digits, the volume id of the EFI partition.
    pub efi: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    /// A command and what it reads from stdin, which may be a secret.
    Run {
        argv: Vec<String>,
        input: Option<String>,
    },
    /// A file with these contents, replacing any there.
    Write { path: String, contents: String },
    /// A symlink at `path`, replacing any file there.
    Link { path: String, to: String },
    /// The part of the installation the following steps belong to, and how far along the whole
    /// installation is when it starts, in percent.
    Stage { name: &'static str, percent: u8 },
}

pub(crate) struct Plan(Vec<Step>);

impl Plan {
    fn stage(&mut self, name: &'static str, percent: u8) {
        self.0.push(Step::Stage { name, percent });
    }

    pub(crate) fn run(&mut self, argv: &[&str]) {
        self.feed(argv, None);
    }

    fn feed(&mut self, argv: &[&str], input: Option<String>) {
        let argv = argv.iter().map(|s| s.to_string()).collect();
        self.0.push(Step::Run { argv, input });
    }

    pub(crate) fn chroot(&mut self, argv: &[&str]) {
        self.run(&[&["arch-chroot", TARGET], argv].concat());
    }

    pub(crate) fn write(&mut self, path: &str, contents: impl Into<String>) {
        self.0.push(Step::Write {
            path: format!("{TARGET}{path}"),
            contents: contents.into(),
        });
    }

    fn mount(&mut self, device: &str, subvolume: &str, at: &str) {
        let options = format!("subvol={subvolume},compress=zstd,noatime");
        let at = format!("{TARGET}{}", at.trim_end_matches('/'));
        self.run(&["mount", "--mkdir", "-o", &options, device, &at]);
    }
}

/// The steps of installing `config`, which must have passed [`Config::check`].
pub(crate) fn steps(config: &Config, ids: &Ids) -> Vec<Step> {
    let mut plan = Plan(Vec::new());
    // pacstrap checks signatures with the live system's keyring, which is set up in the background at
    // boot, and copies it, so that the installed system trusts the same keys.
    plan.stage("Preparing", 0);
    plan.run(&["systemctl", "start", "pacman-init.service"]);
    plan.stage("Preparing the disk", 2);
    let device = disk(&mut plan, config, ids);
    plan.stage("Installing packages from the ISO", PACKAGES_FROM);
    let drivers: Vec<&str> = config
        .gpus
        .iter()
        .flat_map(|gpu| gpu.packages())
        .copied()
        .collect();
    // Vulkan runs llama.cpp on every maker's cards.
    let server: &[&str] = match &config.local {
        Some(choice) if choice.small() => SERVER,
        _ => &[],
    };
    let signed = config.loader == Loader::Signed;
    let packages: Vec<&str> = PACKAGES
        .iter()
        .filter(|package| !signed || !GRUB.contains(package))
        .chain(SIGNED.iter().filter(|_| signed))
        .copied()
        .collect();
    plan.run(
        &[
            &["pacstrap", "-C", "/etc/tessos/install.conf", TARGET],
            &packages[..],
            server,
            &drivers,
        ]
        .concat(),
    );
    plan.stage("Setting up the system", PACKAGES_TO);
    repository(&mut plan, config.channel);
    extra_software(&mut plan);
    settings(&mut plan, config, ids);
    accounts(&mut plan, config);
    plumbing(&mut plan);
    models(&mut plan);
    local_model(&mut plan, config);
    snapshots(&mut plan, &device);
    plan.stage("Installing the boot loader", 85);
    boot::steps(&mut plan, config, ids);
    plan.stage("Finishing", 97);
    session(&mut plan, config);
    // Outside the chroot, where the live system's resolv.conf is no longer mounted over it.
    plan.0.push(Step::Link {
        path: format!("{TARGET}/etc/resolv.conf"),
        to: "/run/systemd/resolve/stub-resolv.conf".into(),
    });
    plan.run(&["umount", "-R", TARGET]);
    if config.encryption.enabled() {
        plan.run(&["udevadm", "settle"]);
        plan.run(&["cryptsetup", "close", "--deferred", MAPPING]);
    }
    plan.0
}

/// Makes an empty partition table with an EFI partition, or clears all but the one to keep.
fn partition_table(plan: &mut Plan, config: &Config) {
    let disk = config.disk.as_str();
    let Some(Esp { others, .. }) = &config.esp else {
        // Signed images hold a kernel each, for the system and its snapshots.
        let size = match config.loader {
            Loader::Grub => "--new=1:0:+1G",
            Loader::Signed => "--new=1:0:+2G",
        };
        plan.run(&["wipefs", "--all", "--force", disk]);
        plan.run(&["sgdisk", "--zap-all", disk]);
        plan.run(&[
            "sgdisk",
            size,
            "--typecode=1:ef00",
            "--change-name=1:EFI",
            disk,
        ]);
        return;
    };
    for number in others {
        plan.run(&["wipefs", "--all", "--force", &config.partition(*number)]);
    }
    let deleted: Vec<String> = others.iter().map(|n| format!("--delete={n}")).collect();
    if !deleted.is_empty() {
        let mut command = vec!["sgdisk"];
        command.extend(deleted.iter().map(String::as_str));
        command.push(disk);
        plan.run(&command);
    }
}

/// GPT with an EFI partition and an optionally encrypted btrfs volume.
fn disk(plan: &mut Plan, config: &Config, ids: &Ids) -> String {
    let number = config.root_number();
    let (disk, efi, partition) = (
        config.disk.as_str(),
        config.efi_partition(),
        config.partition(number),
    );
    let encrypted = config.encryption.enabled();
    partition_table(plan, config);
    plan.run(&[
        "sgdisk",
        &format!("--new={number}:0:0"),
        &format!(
            "--typecode={number}:{}",
            if encrypted { "8309" } else { "8300" }
        ),
        &format!("--change-name={number}:TessOS"),
        disk,
    ]);
    plan.run(&["udevadm", "settle"]);
    if config.esp.is_none() {
        plan.run(&["mkfs.fat", "-F", "32", "-n", "EFI", "-i", &ids.efi, &efi]);
    }
    let device = if encrypted {
        let secret = Some(config.passphrase.clone());
        // GRUB derives the key at boot on one core and many times slower than Linux, so the cost is
        // fixed at RFC 9106's low-memory recommendation instead of measured on the fast side.
        plan.feed(
            &[
                "cryptsetup",
                "luksFormat",
                "--batch-mode",
                "--type=luks2",
                "--pbkdf=argon2id",
                "--pbkdf-memory=65536",
                "--pbkdf-force-iterations=4",
                "--pbkdf-parallel=4",
                "--uuid",
                &ids.luks,
                "--key-file=-",
                &partition,
            ],
            secret.clone(),
        );
        plan.feed(
            &["cryptsetup", "open", "--key-file=-", &partition, MAPPING],
            secret,
        );
        format!("/dev/mapper/{MAPPING}")
    } else {
        partition
    };
    plan.run(&[
        "mkfs.btrfs",
        "-f",
        "-L",
        "tessos",
        "-U",
        &ids.btrfs,
        &device,
    ]);
    plan.run(&["mount", &device, TARGET]);
    for (subvolume, _) in SUBVOLUMES {
        let path = format!("{TARGET}/{subvolume}");
        plan.run(&["btrfs", "subvolume", "create", &path]);
    }
    plan.run(&["umount", TARGET]);
    for (subvolume, at) in SUBVOLUMES {
        plan.mount(&device, subvolume, at);
    }
    let esp = format!("{TARGET}/efi");
    plan.run(&["mount", "--mkdir", "-o", "umask=0077", &efi, &esp]);
    device
}

fn fstab(ids: &Ids) -> String {
    let mut fstab = String::new();
    for (subvolume, at) in SUBVOLUMES {
        fstab += &format!(
            "UUID={} {at} btrfs subvol={subvolume},compress=zstd,noatime 0 0\n",
            ids.btrfs
        );
    }
    let (high, low) = ids.efi.split_at(4);
    fstab += &format!(
        "UUID={}-{} /efi vfat umask=0077 0 2\n",
        high.to_uppercase(),
        low.to_uppercase()
    );
    fstab
}

/// Gives the installed system the TessOS repository: the copy its packages came from, and ahead of it
/// the server of the channel that updates come from.
fn repository(plan: &mut Plan, channel: Channel) {
    let server = match channel {
        Channel::Release => RELEASES,
        Channel::Nightly => NIGHTLY,
    };
    let to = format!("{TARGET}{REPO}");
    plan.run(&["mkdir", "-p", &to]);
    plan.run(&["cp", "-a", &format!("{LIVE_REPO}/."), &to]);
    let section =
        format!("/^\\[core\\]$/i [tessos]\\nSigLevel = Required\\nServer = file://{REPO}\\n");
    let conf = format!("{TARGET}/etc/pacman.conf");
    plan.run(&["sed", "-i", &section, &conf]);
    plan.run(&[
        "sh",
        "-c",
        ADD_RELEASES,
        "sh",
        server,
        REPO,
        &conf,
        LIVE_REPO,
    ]);
    if channel == Channel::Nightly {
        plan.chroot(&["/usr/lib/tessos/tess-channel", "trust"]);
    }
    // pacman keeps a list that is newer than the server's but takes the server's signature, which
    // then doesn't fit. An ISO can be newer than the last build of its channel.
    let list = format!("{TARGET}/var/lib/pacman/sync/tessos.db");
    plan.run(&["touch", "-c", "-d", "2000-01-01", &list]);
}

/// Arch's 32-bit repository, and yay going through the check of `tess-aur`.
fn extra_software(plan: &mut Plan) {
    let conf = format!("{TARGET}/etc/pacman.conf");
    plan.run(&["sed", "-i", "/^#\\[multilib\\]/,+1 s/^#//", &conf]);
    plan.run(&["mkdir", "-p", "/mnt/usr/local/bin"]);
    plan.write(
        "/usr/local/bin/yay",
        "#!/bin/sh\nexec /usr/bin/yay --makepkg /usr/lib/tessos/aur-makepkg \"$@\"\n",
    );
    plan.run(&["chmod", "755", "/mnt/usr/local/bin/yay"]);
}

/// Name, language, time, and the network set up like the live system's.
fn settings(plan: &mut Plan, config: &Config, ids: &Ids) {
    plan.write("/etc/fstab", fstab(ids));
    plan.write("/etc/hostname", format!("{}\n", config.hostname));
    // The live system's os-release, without the lines that describe the image.
    plan.run(&[
        "sed",
        "-n",
        "/^IMAGE_/!w /mnt/etc/os-release",
        "/etc/os-release",
    ]);
    let charset = config.locale.split_once('.').map_or("UTF-8", |(_, c)| c);
    let mut locales = "en_US.UTF-8 UTF-8\n".to_string();
    if config.locale != "en_US.UTF-8" {
        locales += &format!("{} {charset}\n", config.locale);
    }
    plan.write("/etc/locale.gen", locales);
    plan.write("/etc/locale.conf", format!("LANG={}\n", config.locale));
    let mut console = format!("KEYMAP={}\n", config.keymap);
    if config.encryption == Encryption::Full {
        console.push_str("XKBLAYOUT=us\n");
    } else if let Some(k) = config.keyboard() {
        console.push_str(&format!(
            "XKBLAYOUT={}\nXKBVARIANT={}\n",
            k.layout, k.variant
        ));
    }
    plan.write("/etc/vconsole.conf", console);
    plan.0.push(Step::Link {
        path: format!("{TARGET}/etc/localtime"),
        to: format!("/usr/share/zoneinfo/{}", config.timezone),
    });
    plan.chroot(&["locale-gen"]);
    for dir in [
        "/etc/systemd/network",
        "/etc/systemd/system/systemd-networkd-wait-online.service.d",
        "/var/lib/iwd",
    ] {
        let to = format!("{TARGET}{dir}");
        plan.run(&["mkdir", "-p", &to]);
        plan.run(&["cp", "-a", &format!("{dir}/."), &to]);
    }
    plan.run(&["mkdir", "-p", "/mnt/etc/tessos"]);
    plan.write("/etc/tessos/theme.conf", config.appearance.file());
    if let Some(ai) = &config.ai {
        plan.write(tess_agent::CONFIG, ai.file());
    }
    let services: Vec<&str> = SERVICES
        .iter()
        .filter(|service| config.loader == Loader::Grub || **service != "grub-btrfsd.service")
        .copied()
        .collect();
    plan.chroot(&[&["systemctl", "enable"], &services[..]].concat());
}

/// One user who may use sudo; root cannot log in.
fn accounts(plan: &mut Plan, config: &Config) {
    plan.chroot(&[
        "useradd",
        "--create-home",
        "--groups",
        "wheel",
        &config.user,
    ]);
    plan.feed(
        &["arch-chroot", TARGET, "chpasswd"],
        Some(format!("{}:{}\n", config.user, config.password)),
    );
    plan.chroot(&["passwd", "--lock", "root"]);
    plan.write("/etc/sudoers.d/10-wheel", "%wheel ALL=(ALL:ALL) ALL\n");
    plan.run(&["chmod", "440", "/mnt/etc/sudoers.d/10-wheel"]);
}

/// The keyring that the login unlocks, and swap in compressed memory. See `docs/desktop/index.md`.
fn plumbing(plan: &mut Plan) {
    // The password that logs in also opens the keyring, and a new one is given to it.
    let keyring = "optional pam_gnome_keyring.so";
    plan.chroot(&[
        "sed",
        "-i",
        "-e",
        &format!("$a auth {keyring}"),
        "-e",
        &format!("$a session {keyring} auto_start"),
        "/etc/pam.d/greetd",
    ]);
    plan.chroot(&[
        "sed",
        "-i",
        "-e",
        &format!("$a password {keyring}"),
        "/etc/pam.d/passwd",
    ]);
    plan.write(
        "/etc/systemd/zram-generator.conf",
        "[zram0]\nzram-size = min(ram / 2, 8192)\ncompression-algorithm = zstd\n",
    );
    // Swapping to memory is cheap, so it starts early and reads single pages.
    plan.write(
        "/etc/sysctl.d/90-tessos-swap.conf",
        "vm.swappiness = 180\nvm.page-cluster = 0\n",
    );
    // The kernel's own compressed cache in front of it would compress twice.
    plan.write(
        "/etc/tmpfiles.d/tessos-swap.conf",
        "w /sys/module/zswap/parameters/enabled - - - - N\n",
    );
}

/// Lets the owner put models in the store, and points the programs that have a setting for their
/// download folder at it.
fn models(plan: &mut Plan) {
    let cache = format!("{MODELS}/huggingface");
    let llama = format!("{MODELS}/llama.cpp");
    plan.chroot(&[
        "install",
        "-d",
        "-m",
        "2775",
        "-o",
        "root",
        "-g",
        "wheel",
        MODELS,
        &cache,
        &llama,
        tess_strata::DATA,
    ]);
    plan.write(
        "/etc/environment",
        format!("HF_HUB_CACHE={cache}\nLLAMA_CACHE={llama}\n"),
    );
}

/// Has the new system download and serve the chosen model when it starts.
fn local_model(plan: &mut Plan, config: &Config) {
    if let Some(choice) = &config.local {
        plan.write(tess_strata::CHOICE, choice.file());
        let service = format!("tess-strata@{}.service", config.user);
        plan.chroot(&["systemctl", "enable", &service]);
    }
}

/// The snapper config of the root subvolume. `create-config` insists on making `/.snapshots`
/// itself, so its subvolume is swapped for `@snapshots` afterwards.
fn snapshots(plan: &mut Plan, device: &str) {
    let dir = format!("{TARGET}/.snapshots");
    plan.run(&["umount", &dir]);
    plan.run(&["rmdir", &dir]);
    plan.chroot(&["snapper", "--no-dbus", "-c", "root", "create-config", "/"]);
    plan.chroot(&["btrfs", "subvolume", "delete", "/.snapshots"]);
    plan.mount(device, "@snapshots", "/.snapshots");
    plan.run(&["chmod", "750", &dir]);
    plan.chroot(&[
        "snapper",
        "--no-dbus",
        "-c",
        "root",
        "set-config",
        "TIMELINE_CREATE=no",
        "NUMBER_LIMIT=20",
        "NUMBER_LIMIT_IMPORTANT=10",
    ]);
}

/// The login screen on the first terminal, and the owner's Hyprland session behind it.
fn session(plan: &mut Plan, config: &Config) {
    let layout = |text: &str| match config.keyboard() {
        Some(keyboard) => keyboard.set_in(text),
        None => text.to_string(),
    };
    plan.run(&["mkdir", "-p", "/mnt/etc/xdg/hypr"]);
    plan.write(
        "/etc/xdg/hypr/hyprland.lua",
        layout(include_str!("../files/hyprland.lua")),
    );
    plan.write(
        "/etc/tessos/greeter.lua",
        layout(include_str!("../files/greeter.lua")),
    );
    let mut greetd = "[terminal]\nvt = 1\n\n[default_session]\n\
         command = \"env HOME=/var/lib/tess-greeter start-hyprland -- -c /etc/tessos/greeter.lua\"\n\
         user = \"greeter\"\n"
        .to_string();
    if config.autologin {
        // greetd runs this once after a start; after a logout the login screen is back.
        greetd += &format!(
            "\n[initial_session]\ncommand = \"tess-greeter session\"\nuser = \"{}\"\n",
            config.user
        );
    }
    plan.write("/etc/greetd/config.toml", greetd);
    // Hyprland wants a home of its own, and greetd's user has none.
    plan.chroot(&[
        "install",
        "-d",
        "-o",
        "greeter",
        "-g",
        "greeter",
        "/var/lib/tess-greeter",
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Gpu, example};

    fn ids() -> Ids {
        Ids {
            luks: "luks-id".into(),
            btrfs: "btrfs-id".into(),
            efi: "0123abcd".into(),
        }
    }

    fn argvs(steps: &[Step]) -> Vec<String> {
        steps
            .iter()
            .filter_map(|step| match step {
                Step::Run { argv, .. } => Some(argv.join(" ")),
                Step::Write { .. } | Step::Link { .. } | Step::Stage { .. } => None,
            })
            .collect()
    }

    #[test]
    fn secrets_are_only_given_on_stdin() {
        let config = example();
        for step in steps(&config, &ids()) {
            let shown = match step {
                Step::Run { argv, .. } => argv.join(" "),
                Step::Write { contents, .. } => contents,
                Step::Link { to, .. } => to,
                Step::Stage { name, .. } => name.to_string(),
            };
            assert!(!shown.contains(&config.passphrase), "{shown}");
            assert!(!shown.contains(&config.password), "{shown}");
        }
    }

    #[test]
    fn only_the_chosen_disk_is_wiped() {
        let mut config = example();
        config.disk = "/dev/nvme1n1".into();
        for line in argvs(&steps(&config, &ids())) {
            for word in line.split(' ') {
                assert!(!word.starts_with("/dev/nvme") || word.starts_with("/dev/nvme1n1"));
                assert!(!word.starts_with("/dev/sd") && !word.starts_with("/dev/vd"));
            }
        }
    }

    #[test]
    fn the_choices_reach_the_installed_system() {
        let mut config = example();
        config.keymap = "de-latin1".into();
        config.gpus = vec![Gpu::Amd];
        config.ai = Some(tess_agent::Strata {
            server: ([10, 0, 2, 2], 8080).into(),
            model: "Qwen4".into(),
        });
        let steps = steps(&config, &ids());
        assert!(argvs(&steps).iter().any(|a| a.ends_with(" vulkan-radeon")));
        assert!(!argvs(&steps).iter().any(|a| a.contains("pacman -Sy")));
        assert!(argvs(&steps).iter().any(|a| {
            a.starts_with("pacstrap -C /etc/tessos/install.conf /mnt ")
                && a.contains(" tess-agent ")
                && a.contains(" tess-notifications ")
        }));
        let wrote = |end: &str, part: &str| {
            steps.iter().any(|step| {
                matches!(step, Step::Write { path, contents }
                    if path.ends_with(end) && contents.contains(part))
            })
        };
        assert!(wrote("hyprland.lua", "kb_layout = \"de\""));
        assert!(wrote(
            "hyprland.lua",
            r#"hl.exec_cmd("tess-notifications")"#
        ));
        assert!(wrote("hyprland.lua", "tess-notifications history"));
        assert!(wrote("hyprland.lua", r#"("XCURSOR_THEME", "Adwaita")"#));
        assert!(wrote("hyprland.lua", "tess-shell idle"));
        assert!(wrote("hyprland.lua", "/usr/share/tessos/stacking.lua"));
        assert!(wrote("hyprland.lua", ".config/tessos/plugins.conf"));
        assert!(wrote(
            "hyprland.lua",
            r#""SUPER + L", hl.dsp.exec_cmd("tess-shell lock")"#
        ));
        assert!(wrote(
            "hyprland.lua",
            r#""SUPER + P", hl.dsp.exec_cmd("tess-bar power-menu")"#
        ));
        assert!(wrote(
            "hyprland.lua",
            r#""SUPER + F", hl.dsp.exec_cmd("tess-files")"#
        ));
        assert!(wrote(
            "hyprland.lua",
            r#""SUPER + S", hl.dsp.exec_cmd("tess-snip")"#
        ));
        assert!(wrote("hyprland.lua", r#""tess-clipboard serve""#));
        assert!(wrote("hyprland.lua", r#""tess-switch serve""#));
        assert!(wrote("hyprland.lua", r#""tess-switch done""#));
        assert!(wrote(
            "hyprland.lua",
            r#""CTRL + SHIFT + Escape", hl.dsp.exec_cmd("tess-tasks")"#
        ));
        let contents = steps
            .iter()
            .find_map(|step| match step {
                Step::Write { path, contents } if path == "/mnt/etc/tessos/ai.conf" => {
                    Some(contents)
                }
                _ => None,
            })
            .expect("installed settings");
        assert_eq!(
            Some(tess_agent::Strata::parse(contents).expect("agent settings")),
            config.ai
        );
        assert!(wrote(
            "theme.conf",
            "theme=Office\nmode=dark\nseed=Original\n"
        ));
    }

    #[test]
    fn nvidias_driver_is_built_and_keeps_nouveau_out_of_the_initramfs() {
        let hooks = |gpu| {
            let mut config = example();
            config.gpus = vec![gpu];
            let steps = steps(&config, &ids());
            let pacstrap = argvs(&steps)
                .into_iter()
                .find(|a| a.starts_with("pacstrap "))
                .expect("pacstrap");
            let hooks = steps
                .iter()
                .find_map(|step| match step {
                    Step::Write { path, contents } if path.ends_with("tessos.conf") => {
                        Some(contents.clone())
                    }
                    _ => None,
                })
                .expect("hooks");
            (pacstrap, hooks)
        };
        let (packages, hooks_of_nvidia) = hooks(Gpu::Nvidia);
        assert!(packages.ends_with(" linux-headers nvidia-open-dkms nvidia-utils"));
        assert!(!hooks_of_nvidia.contains(" kms "));
        assert!(hooks(Gpu::Amd).1.contains(" kms "));
    }

    #[test]
    fn a_local_model_is_left_for_the_new_system_to_download() {
        let mut config = example();
        let plain = steps(&config, &ids());
        config.local = Some(tess_strata::Choice {
            family: "swift".into(),
            model: "IQ2_XS".into(),
            download_gb: 68,
        });
        let steps = steps(&config, &ids());
        assert!(steps.iter().any(|step| matches!(step, Step::Write { path, contents }
            if path == "/mnt/etc/tessos/strata.conf" && contents == "family=swift\nmodel=IQ2_XS\ndownload_gb=68\n")));
        let enables = |steps: &[Step]| {
            argvs(steps)
                .iter()
                .any(|a| a.ends_with("systemctl enable tess-strata@tess.service"))
        };
        assert!(enables(&steps) && !enables(&plain));
    }

    #[test]
    fn only_one_password_logs_in_by_itself() {
        let logs_in = |autologin| {
            let mut config = example();
            config.autologin = autologin;
            steps(&config, &ids()).iter().any(|step| {
                matches!(step, Step::Write { contents, .. }
                    if contents.contains("[initial_session]") && contents.contains("\"tess\""))
            })
        };
        assert!(logs_in(true) && !logs_in(false));
    }

    #[test]
    fn only_a_nightly_system_trusts_the_nightly_key() {
        let mut config = example();
        let mut of = |channel| {
            config.channel = channel;
            argvs(&steps(&config, &ids())).join("\n")
        };
        let (release, nightly) = (of(Channel::Release), of(Channel::Nightly));
        assert!(release.contains(RELEASES) && !release.contains(NIGHTLY));
        assert!(!release.contains("tess-channel"));
        assert!(nightly.contains(NIGHTLY) && !nightly.contains(RELEASES));
        assert!(nightly.contains("arch-chroot /mnt /usr/lib/tessos/tess-channel trust"));
    }

    #[test]
    fn the_first_update_replaces_the_list_of_the_iso() {
        let all = argvs(&steps(&example(), &ids()));
        let at = |start: &str| all.iter().position(|argv| argv.starts_with(start));
        let aged = at("touch -c -d 2000-01-01 /mnt/var/lib/pacman/sync/tessos.db");
        assert!(aged.is_some() && aged > at("pacstrap"));
    }

    #[test]
    fn a_server_that_may_be_missing_is_asked_first() {
        let dir = std::env::temp_dir().join(format!("tess-installer-repo-{}", std::process::id()));
        let listed = |server: &str, files: &[(&str, &str)]| {
            let repo = dir.join("repo");
            let _ = std::fs::remove_dir_all(&repo);
            std::fs::create_dir_all(&repo).expect("folder");
            for (name, contents) in files {
                std::fs::write(repo.join(name), contents).expect("file");
            }
            let conf = dir.join("pacman.conf");
            std::fs::write(&conf, "[tessos]\nServer = file:///copy\n").expect("conf");
            let status = std::process::Command::new("sh")
                .args(["-c", ADD_RELEASES, "sh", server, "/copy"])
                .args([&conf, &repo])
                .status()
                .expect("sh");
            assert!(status.success());
            std::fs::read_to_string(&conf).expect("conf")
        };
        let with = |server: &str| format!("[tessos]\nServer = {server}\nServer = file:///copy\n");
        std::fs::create_dir_all(&dir).expect("folder");
        std::fs::write(dir.join("tessos.db"), "").expect("database");
        let there = format!("file://{}", dir.display());
        let gone = format!("{there}/none");
        // A development build may come before any release.
        let dev = ("tessos-dev.gpg", "");
        assert_eq!(listed(&there, &[dev]), with(&there));
        assert_eq!(listed(&gone, &[dev]), "[tessos]\nServer = file:///copy\n");
        assert_eq!(listed(&gone, &[]), with(&gone));
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn the_login_opens_the_keyring_and_the_session_asks_for_passwords() {
        let file = std::env::temp_dir().join(format!("tess-pam-{}", std::process::id()));
        for (path, added) in [
            (
                "/etc/pam.d/greetd",
                "auth optional pam_gnome_keyring.so\n\
                 session optional pam_gnome_keyring.so auto_start\n",
            ),
            (
                "/etc/pam.d/passwd",
                "password optional pam_gnome_keyring.so\n",
            ),
        ] {
            let steps = steps(&example(), &ids());
            let change = steps.iter().find_map(|step| match step {
                Step::Run { argv, .. } if argv.last().is_some_and(|a| a == path) => Some(argv),
                _ => None,
            });
            let sed = change.expect("a change").iter().skip_while(|a| *a != "sed");
            let args: Vec<&String> = sed.skip(1).filter(|a| *a != path).collect();
            std::fs::write(&file, "auth include login\n").expect("a file");
            let status = std::process::Command::new("sed")
                .args(args)
                .arg(&file)
                .status();
            assert!(status.expect("sed").success());
            let pam = std::fs::read_to_string(&file).expect("a file");
            assert_eq!(pam, format!("auth include login\n{added}"));
        }
        std::fs::remove_file(&file).expect("clean");
        let session = include_str!("../../shell/files/session.lua");
        assert!(session.contains("tess-auth serve"));
        // Chosen by name, or pacman picks JACK's own server, which excludes PipeWire's.
        // Laptops with a sound DSP are silent without its firmware.
        // Without the regulatory database Wi-Fi keeps to the most restrictive channels and power.
        for package in [
            "tess-auth",
            "gnome-keyring",
            "pipewire-jack",
            "sof-firmware",
            "wireless-regdb",
        ] {
            assert!(PACKAGES.contains(&package), "{package}");
        }
    }

    #[test]
    fn fstab_names_every_mount() {
        let fstab = fstab(&ids());
        assert!(fstab.contains("UUID=btrfs-id /.snapshots btrfs subvol=@snapshots,"));
        assert!(fstab.contains(" /var/lib/tessos/models btrfs subvol=@models,"));
        assert!(fstab.ends_with("UUID=0123-ABCD /efi vfat umask=0077 0 2\n"));
    }

    #[test]
    fn the_boot_screen_asks_and_the_key_is_nowhere_on_disk() {
        let mut config = example();
        config.appearance.preset = g1::uic::ThemePreset::Terminal;
        let steps = steps(&config, &ids());
        let written: String = steps
            .iter()
            .filter_map(|step| match step {
                Step::Write { contents, .. } => Some(contents.as_str()),
                _ => None,
            })
            .collect();
        // The initramfs is not encrypted, so it must not hold a key.
        assert!(!written.contains("FILES="));
        assert!(!argvs(&steps).iter().any(|a| a.contains("luksAddKey")));
        assert!(written.contains("block tess-unlock encrypt"));
        assert!(written.contains("linux /tessos/vmlinuz-linux cryptdevice=UUID=luks-id:root"));
        assert!(written.contains("cryptomount -u luksid"));
        assert!(
            argvs(&steps)
                .iter()
                .any(|a| a.ends_with(&format!("tess-boot-theme {}", config.appearance.file())))
        );
        assert!(written.contains("theme=Terminal"));
    }

    #[test]
    fn a_kept_efi_partition_is_neither_wiped_nor_formatted() {
        let mut config = example();
        config.disk = "/dev/nvme0n1".into();
        for (number, others, root) in [(1, vec![2, 3], 2), (3, vec![1, 2], 1)] {
            config.esp = Some(Esp {
                number,
                volume: "feedbeef".into(),
                free: 1 << 30,
                others,
            });
            let commands = argvs(&steps(&config, &ids()));
            let esp = format!("/dev/nvme0n1p{number}");
            for command in &commands {
                assert!(!command.contains("--zap-all"), "{command}");
                assert!(!command.starts_with("mkfs.fat"), "{command}");
                assert!(
                    !command.contains(&format!("--delete={number}")),
                    "{command}"
                );
                assert!(!command.ends_with("--force /dev/nvme0n1"), "{command}");
                assert!(
                    !command.contains(&esp) || command.starts_with("mount "),
                    "{command}"
                );
            }
            assert!(commands.iter().any(|c| c
                == &format!(
                    "sgdisk --new={root}:0:0 --typecode={root}:8309 \
                 --change-name={root}:TessOS /dev/nvme0n1"
                )));
        }
    }

    #[test]
    fn signed_boot_leaves_grub_out_and_sets_up_the_tpm() {
        let mut config = example();
        config.loader = Loader::Signed;
        config.tpm = true;
        let steps = steps(&config, &ids());
        let commands = argvs(&steps);
        let written = |end: &str| {
            steps.iter().find_map(|step| match step {
                Step::Write { path, contents } if path.ends_with(end) => Some(contents.as_str()),
                _ => None,
            })
        };
        assert!(!commands.iter().any(|c| c.contains("grub")));
        assert!(written("grub.cfg").is_none() && written("/post/tessos-esp").is_none());
        assert_eq!(
            written("/etc/tessos/boot.conf"),
            Some(
                "options=cryptdevice=UUID=luks-id:root root=/dev/mapper/root\n\
                 luks=luks-id\ntpm=on\nsealed=no\n"
            )
        );
        assert!(written("tessos.conf").is_some_and(|hooks| {
            hooks.contains(" tess-unlock encrypt tess-snapshots filesystems ")
        }));
        // The images are built with the initramfs, which needs the keys and the hook first.
        let at = |part: &str| {
            commands
                .iter()
                .position(|c| c.contains(part))
                .expect("a step")
        };
        assert!(at("tess-boot keys") < at("tess-boot-theme"));
        assert!(at("/post/tessos-image") < at("tess-boot-theme"));
        assert!(at("tess-boot-theme") < at("tess-boot install"));
    }

    #[test]
    fn boot_and_storage_agree_in_every_mode() {
        for mode in [Encryption::Full, Encryption::Partial, Encryption::None] {
            let mut config = example();
            config.encryption = mode;
            config.disk = "/dev/nvme0n1".into();
            config.keymap = "fr_CH-latin1".into();
            if !mode.enabled() {
                config.passphrase.clear();
            }
            assert_eq!(config.check(), Ok(()));
            let steps = steps(&config, &ids());
            let commands = argvs(&steps);
            let file = |name: &str| {
                steps.iter().find_map(|s| match s {
                    Step::Write { path, contents } if path.ends_with(name) => {
                        Some(contents.as_str())
                    }
                    _ => None,
                })
            };
            let grub = file("/grub.cfg").expect("menu");
            let hooks = file("/mkinitcpio.conf.d/tessos.conf").expect("hooks");
            let console = file("/vconsole.conf").expect("layout");
            let partial = mode == Encryption::Partial;
            let full = mode == Encryption::Full;
            assert_eq!(file("/post/tessos-esp").is_some(), partial);
            assert_eq!(grub.contains("linux /tessos/"), partial);
            assert_eq!(grub.contains("initrd /@/boot/"), !partial);
            assert_eq!(
                grub.matches("cryptomount").count(),
                usize::from(full) + usize::from(mode.enabled())
            );
            assert_eq!(grub.contains("cryptdevice="), mode.enabled());
            assert_eq!(grub.contains("root=UUID=btrfs-id"), !mode.enabled());
            assert_eq!(hooks.contains("plymouth encrypt"), full);
            assert_eq!(hooks.contains("tess-unlock encrypt"), partial);
            assert_eq!(hooks.contains("plymouth"), !partial);
            assert_eq!(hooks.contains(" encrypt "), mode.enabled());
            assert_eq!(hooks.contains("keyboard keymap"), !full);
            assert_eq!(console.contains("XKBLAYOUT=ch\nXKBVARIANT=fr"), !full);
            assert_eq!(console.contains("XKBLAYOUT=us"), full);
            assert_eq!(
                commands
                    .iter()
                    .filter(|c| c.starts_with("cryptsetup "))
                    .count(),
                if mode.enabled() { 3 } else { 0 }
            );
            if mode.enabled() {
                assert_eq!(
                    &commands[commands.len() - 3..],
                    [
                        "umount -R /mnt",
                        "udevadm settle",
                        "cryptsetup close --deferred root",
                    ]
                );
            } else {
                assert_eq!(commands.last().map(String::as_str), Some("umount -R /mnt"));
            }
            let device = if mode.enabled() {
                "/dev/mapper/root"
            } else {
                "/dev/nvme0n1p2"
            };
            for command in commands.iter().filter(|c| {
                c.starts_with("mkfs.btrfs") || (c.starts_with("mount ") && !c.ends_with("/efi"))
            }) {
                assert!(command.contains(device), "{command}");
            }
        }
    }
}
