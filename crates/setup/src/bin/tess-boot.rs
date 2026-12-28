//! `tess-boot`: the signed boot files of a TessOS that starts with systemd-boot, the Secure Boot keys
//! and unlocking the disk with the TPM. See `docs/setup/boot.md`.
//!
//! The kernel, the initramfs and the kernel's options are one signed file on the EFI partition, a
//! unified kernel image. It carries signatures of the measurements it leads to, and the TPM gives
//! the disk's key only to those, and only until the initramfs is done with the disk.

#![allow(clippy::print_stdout, clippy::print_stderr)]

use g1::cli::{Args, Commands};
use std::io::{BufRead, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

/// What the installer chose. Without it the system starts with GRUB.
const CONFIG: &str = "/etc/tessos/boot.conf";
/// Exists in a system started from a snapshot, where nothing written to `/etc` stays.
const IN_SNAPSHOT: &str = "/run/tessos-snapshot";
const ESP: &str = "/efi";
const IMAGES: &str = "/efi/EFI/Linux";
const IMAGE: &str = "tessos.efi";
/// The start of the names of images that only start snapshots, before the kernel's version.
const OLD_IMAGE: &str = "tessos-snapshots-";
/// The most images kept for the kernels of snapshots.
const OLD_KERNELS: usize = 2;
const DB_KEY: &str = "/var/lib/sbctl/keys/db/db.key";
const DB_CERTIFICATE: &str = "/var/lib/sbctl/keys/db/db.pem";
/// The key pair that signs measurements.
const PCR: &str = "/var/lib/tessos/boot";
const LOADER: &str = "/usr/lib/systemd/boot/efi/systemd-bootx64.efi";
const EFIVARS: &str = "/sys/firmware/efi/efivars";
const GLOBAL: &str = "8be4df61-93ca-11d2-aa0d-00e098032b8c";
/// The variables of systemd-stub, which the images start with.
const SYSTEMD: &str = "4a67b082-0a4c-41cf-b6c7-440b29bb8c4f";
/// Where `tess-unlock` leaves a typed passphrase when the TPM should have opened the disk.
const PASSPHRASE: &str = "/run/tess-boot/passphrase";
const SNAPSHOTS: &str = "/.snapshots";

/// Signed boot files, Secure Boot and unlocking the disk with the TPM.
#[derive(Args)]
struct Cli {
    #[command]
    command: Action,
}

#[derive(Commands)]
enum Action {
    /// Show how this computer starts.
    Status,
    /// Print the status for the apps.
    Report,
    /// Make the signing keys, unless they are there.
    Keys,
    /// Put the boot loader on the EFI partition, and the keys into firmware that takes them.
    Install,
    /// Remove the firmware's entries of an earlier TessOS, which `grub-install` would leave as they are.
    Forget,
    /// Build and sign the boot image, and those for snapshots with other kernels.
    Build {
        /// The system to take the kernel from.
        #[arg(default = "/")]
        root: PathBuf,
        /// Build only the image of that system, at this path.
        to: Option<PathBuf>,
    },
    /// Sign the boot loader again after an update.
    Loader,
    /// Put the keys into the firmware, which has to be in Setup Mode.
    Enroll,
    /// Set unlocking the disk with the TPM: on, pin or off. Reads the disk passphrase and then the
    /// PIN from standard input, a line each.
    Tpm {
        #[arg(positional)]
        mode: String,
    },
    /// Give the TPM the disk's key again with the passphrase typed at startup.
    Renew,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tpm {
    #[default]
    Off,
    On,
    Pin,
}

impl Tpm {
    fn name(self) -> &'static str {
        match self {
            Tpm::Off => "off",
            Tpm::On => "on",
            Tpm::Pin => "pin",
        }
    }

    fn parse(name: &str) -> Result<Tpm, String> {
        [Tpm::Off, Tpm::On, Tpm::Pin]
            .into_iter()
            .find(|tpm| tpm.name() == name)
            .ok_or_else(|| format!("{name} is not on, pin or off"))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Config {
    /// The kernel's options, without the subvolume.
    options: String,
    /// The UUID of the encrypted volume, empty without one.
    luks: String,
    tpm: Tpm,
    /// Whether the TPM holds the disk's key.
    sealed: bool,
}

impl Config {
    fn parse(text: &str) -> Result<Config, String> {
        let mut config = Config::default();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("options", value)) => config.options = value.trim().into(),
                Some(("luks", value)) => config.luks = value.trim().into(),
                Some(("tpm", value)) => config.tpm = Tpm::parse(value.trim())?,
                Some(("sealed", value)) => config.sealed = value.trim() == "yes",
                _ => {}
            }
        }
        if config.options.is_empty() {
            return Err(format!("{CONFIG} has no options"));
        }
        Ok(config)
    }

    fn text(&self) -> String {
        format!(
            "options={}\nluks={}\ntpm={}\nsealed={}\n",
            self.options,
            self.luks,
            self.tpm.name(),
            if self.sealed { "yes" } else { "no" }
        )
    }

    /// `None` on a system that starts with GRUB.
    fn read() -> Result<Option<Config>, String> {
        Config::of(Path::new("/"))
    }

    /// The config of the system in `root`.
    fn of(root: &Path) -> Result<Option<Config>, String> {
        let path = root.join(CONFIG.trim_start_matches('/'));
        match std::fs::read_to_string(&path) {
            Ok(text) => Config::parse(&text).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("can't read {}: {e}", path.display())),
        }
    }

    fn needed() -> Result<Config, String> {
        Config::read()?.ok_or_else(|| {
            "this system starts with GRUB, which takes no part in Secure Boot here".into()
        })
    }

    fn save(&self) -> Result<(), String> {
        g1::fs::write_atomic(CONFIG, self.text().as_bytes())
            .map_err(|e| format!("can't write {CONFIG}: {e}"))
    }

    fn normal(&self) -> String {
        format!(
            "{} rootflags=subvol=@ rw quiet splash loglevel=3",
            self.options
        )
    }

    /// The initramfs asks which snapshot to start, so new ones need no new image.
    fn snapshots(&self) -> String {
        format!(
            "{} rw quiet loglevel=3 plymouth.enable=0 tessos_snapshots=1 \
             systemd.mask=systemd-remount-fs.service",
            self.options
        )
    }
}

/// What the firmware and the TPM say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Machine {
    secure_boot: bool,
    setup_mode: bool,
    tpm: bool,
    /// Started from an image like ours, which the TPM measured.
    measured: bool,
}

impl Machine {
    fn read() -> Machine {
        // A variable starts with four bytes of attributes.
        let on = |name: &str| {
            std::fs::read(format!("{EFIVARS}/{name}-{GLOBAL}"))
                .is_ok_and(|bytes| bytes.get(4) == Some(&1))
        };
        Machine {
            secure_boot: on("SecureBoot"),
            setup_mode: on("SetupMode"),
            tpm: std::fs::read_to_string("/sys/class/tpm/tpm0/tpm_version_major")
                .is_ok_and(|version| version.trim() == "2"),
            measured: Path::new(EFIVARS)
                .join(format!("StubPcrKernelImage-{SYSTEMD}"))
                .exists(),
        }
    }

    /// Why the TPM can't hold the disk's key, if it can't.
    fn problem(self, config: &Config) -> Option<&'static str> {
        if config.luks.is_empty() {
            Some("the disk is not encrypted")
        } else if !self.tpm {
            Some("this computer has no TPM 2.0, or it is off in the firmware")
        } else if !self.secure_boot {
            Some("Secure Boot is off, so anything could ask the TPM for the key")
        } else if !self.measured {
            Some("this start was not measured: restart, and choose TessOS in the boot menu")
        } else {
            None
        }
    }
}

fn run(command: &[&str]) -> Result<(), String> {
    run_with(command, &[])
}

/// Runs a program and passes on what it said when it fails.
fn run_with(command: &[&str], environment: &[(&str, &str)]) -> Result<(), String> {
    let out = Command::new(command[0])
        .args(&command[1..])
        .envs(environment.iter().copied())
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run {}: {e}", command[0]))?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(format!("{} failed: {said}", command[0]))
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn pcr_key() -> String {
    format!("{PCR}/pcr.key")
}

fn pcr_public() -> String {
    format!("{PCR}/pcr.pub")
}

fn make_keys() -> Result<(), String> {
    if !Path::new(DB_KEY).exists() {
        run(&["/usr/bin/sbctl", "create-keys"])?;
    }
    if Path::new(&pcr_public()).exists() {
        return Ok(());
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(PCR)
        .map_err(|e| format!("can't create {PCR}: {e}"))?;
    let openssl = "/usr/bin/openssl";
    let bits = "rsa_keygen_bits:2048";
    run(&[
        openssl,
        "genpkey",
        "-algorithm",
        "RSA",
        "-pkeyopt",
        bits,
        "-out",
        &pcr_key(),
    ])?;
    run(&[
        openssl,
        "pkey",
        "-in",
        &pcr_key(),
        "-pubout",
        "-out",
        &pcr_public(),
    ])
}

/// `bootctl` takes the signed copy beside the boot loader when there is one.
fn sign_loader() -> Result<(), String> {
    run(&[
        "/usr/lib/systemd/systemd-sbsign",
        "sign",
        "--private-key",
        DB_KEY,
        "--certificate",
        DB_CERTIFICATE,
        "--output",
        &format!("{LOADER}.signed"),
        LOADER,
    ])
}

fn install() -> Result<(), String> {
    Config::needed()?;
    make_keys()?;
    sign_loader()?;
    let esp = format!("--esp-path={ESP}");
    // In the installer's chroot bootctl leaves the firmware's boot entries alone without a word.
    run(&["/usr/bin/bootctl", "install", &esp, "--variables=no"])?;
    if let Err(e) = add_to_firmware() {
        eprintln!("tess-boot: {e}. The firmware can still start the disk by itself.");
    }
    for id in forget_lost_systems(Path::new(ESP), |uuid| {
        Path::new("/dev/disk/by-uuid").join(uuid).exists()
    }) {
        println!("removed the boot entry {id}, whose system is gone");
    }
    // An image starts with its own signed options, so the menu offers no others.
    std::fs::write(
        format!("{ESP}/loader/loader.conf"),
        format!("default {IMAGE}\ntimeout 3\nconsole-mode keep\neditor no\n"),
    )
    .map_err(|e| format!("can't write loader.conf: {e}"))?;
    if Machine::read().setup_mode {
        enroll()?;
    }
    Ok(())
}

fn output(command: &[&str]) -> Result<String, String> {
    let out = Command::new(command[0])
        .args(&command[1..])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run {}: {e}", command[0]))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(format!("{} failed: {said}", command[0]))
}

/// The numbers of the entries named TessOS in what `efibootmgr` lists.
fn firmware_entries(list: &str) -> Vec<String> {
    list.lines()
        .filter_map(|line| {
            let (number, rest) = line.strip_prefix("Boot")?.split_at_checked(4)?;
            let label = rest.trim_start_matches('*').split('\t').next()?;
            let hex = number.chars().all(|c| c.is_ascii_hexdigit());
            (hex && label.trim() == "TessOS").then(|| number.to_string())
        })
        .collect()
}

fn forget() -> Result<(), String> {
    let efibootmgr = "/usr/bin/efibootmgr";
    for entry in firmware_entries(&output(&[efibootmgr])?) {
        run(&[
            efibootmgr,
            "--quiet",
            "--bootnum",
            &entry,
            "--delete-bootnum",
        ])?;
    }
    Ok(())
}

/// Makes the boot loader the first the firmware starts, in place of earlier entries of its name.
fn add_to_firmware() -> Result<(), String> {
    let partition = output(&["/usr/bin/findmnt", "-nro", "SOURCE", "-t", "vfat", ESP])?;
    let place = ["-dnro", "PKNAME,PARTN", partition.trim()];
    let place = output(&[&["/usr/bin/lsblk"][..], &place].concat())?;
    let (disk, number) = place
        .trim()
        .split_once(' ')
        .ok_or_else(|| format!("{ESP} is not on a partition of a disk"))?;
    forget()?;
    run(&[
        "/usr/bin/efibootmgr",
        "--quiet",
        "--create",
        "--disk",
        &format!("/dev/{disk}"),
        "--part",
        number.trim(),
        "--label",
        "TessOS",
        "--loader",
        "\\EFI\\systemd\\systemd-bootx64.efi",
    ])
}

/// Whether the boot options open something in the initramfs, so that the root need not be there now:
/// an encrypted disk that is locked, or volumes and arrays that nothing assembled.
fn appears_later(option: &str) -> bool {
    const PREFIXES: [&str; 6] = [
        "rd.luks.",
        "luks.",
        "cryptdevice=",
        "cryptkey=",
        "rd.lvm.",
        "rd.md.",
    ];
    PREFIXES.iter().any(|prefix| option.starts_with(prefix))
}

/// Removes the entries on a kept EFI partition whose root is on no disk, with their kernels.
/// Returns their names. An entry whose root only appears once its initramfs ran is kept.
fn forget_lost_systems(esp: &Path, exists: impl Fn(&str) -> bool) -> Vec<String> {
    let mut removed = Vec::new();
    let entries = std::fs::read_dir(esp.join("loader/entries"));
    for entry in entries.into_iter().flatten().flatten() {
        let path = entry.path();
        let Ok(conf) = std::fs::read_to_string(&path) else {
            continue;
        };
        let fields = || {
            conf.lines()
                .filter_map(|l| l.trim().split_once([' ', '\t']))
        };
        let options: Vec<&str> = fields()
            .filter(|(key, _)| *key == "options")
            .flat_map(|(_, value)| value.split_whitespace())
            .collect();
        if options.iter().any(|option| appears_later(option)) {
            continue;
        }
        let root = options
            .iter()
            .find_map(|word| word.strip_prefix("root=UUID="));
        if root.is_none_or(|uuid| uuid.is_empty() || uuid.contains('/') || exists(uuid)) {
            continue;
        }
        for (_, file) in fields().filter(|(key, _)| ["linux", "initrd", "efi"].contains(key)) {
            let file = file.trim().trim_start_matches('/');
            if file.split('/').any(|part| part == "..") {
                continue;
            }
            let file = esp.join(file);
            drop(std::fs::remove_file(&file));
            // Only folders that are empty now go.
            for folder in file.ancestors().skip(1).take_while(|folder| *folder != esp) {
                if std::fs::remove_dir(folder).is_err() {
                    break;
                }
            }
        }
        if std::fs::remove_file(&path).is_ok() {
            removed.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    removed
}

fn enroll() -> Result<(), String> {
    if !Machine::read().setup_mode {
        return Err(
            "the firmware is not in Setup Mode: clear its Secure Boot keys in the firmware \
             settings and start this again"
                .into(),
        );
    }
    // Microsoft's keys start Windows, and the firmware of many graphics cards.
    run(&["/usr/bin/sbctl", "enroll-keys", "--microsoft"])
}

/// The version of the Arch kernel in the system at `root`, whose files are in its `/boot`.
fn kernel(root: &Path) -> Option<String> {
    let boot = |name: &str| root.join("boot").join(name).is_file();
    if !boot("vmlinuz-linux") || !boot("initramfs-linux.img") {
        return None;
    }
    std::fs::read_dir(root.join("usr/lib/modules"))
        .ok()?
        .flatten()
        .find(|entry| {
            std::fs::read_to_string(entry.path().join("pkgbase"))
                .is_ok_and(|base| base.trim() == "linux")
        })
        .and_then(|entry| entry.file_name().into_string().ok())
}

/// The kernels of the snapshots in `folder` other than `current`, from the newest snapshot on, each
/// with the system to take it from.
fn old_kernels(folder: &Path, current: &str) -> Vec<(String, PathBuf)> {
    let mut numbers: Vec<u32> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect();
    numbers.sort_by_key(|number| std::cmp::Reverse(*number));
    let mut kernels: Vec<(String, PathBuf)> = Vec::new();
    for number in numbers {
        let root = folder.join(number.to_string()).join("snapshot");
        let Some(version) = kernel(&root) else {
            continue;
        };
        if version != current && kernels.iter().all(|(known, _)| *known != version) {
            kernels.push((version, root));
        }
        if kernels.len() == OLD_KERNELS {
            break;
        }
    }
    kernels
}

/// The file at `to` replaced in one step by what `make` writes.
fn replace(to: &Path, make: impl Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    let new = PathBuf::from(format!("{}.new", text(to)));
    let result = make(&new).and_then(|()| {
        std::fs::File::open(&new)
            .and_then(|file| file.sync_all())
            .and_then(|()| std::fs::rename(&new, to))
            .map_err(|e| format!("can't write {}: {e}", to.display()))
    });
    if result.is_err() {
        drop(std::fs::remove_file(&new));
    }
    result
}

/// The arguments of `ukify` for an image of the kernel of `root`. `profile` is a file with the
/// second entry of the boot menu.
fn image(
    root: &Path,
    version: &str,
    os: &str,
    options: &str,
    profile: Option<&str>,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "/usr/bin/ukify".into(),
        "build".into(),
        format!("--linux={}", text(&root.join("boot/vmlinuz-linux"))),
        format!("--initrd={}", text(&root.join("boot/initramfs-linux.img"))),
        format!("--cmdline={options}"),
        format!("--os-release={os}"),
        format!("--uname={version}"),
        format!("--pcr-private-key={}", pcr_key()),
        format!("--pcr-public-key={}", pcr_public()),
        "--pcr-banks=sha256".into(),
        // The one moment the TPM gives the key: `tess-unlock` ends it before the root is mounted.
        "--phases=enter-initrd".into(),
        "--signtool=systemd-sbsign".into(),
        "--no-sign-kernel".into(),
        format!("--secureboot-private-key={DB_KEY}"),
        format!("--secureboot-certificate={DB_CERTIFICATE}"),
    ];
    if let Some(profile) = profile {
        args.push("--profile=ID=main".into());
        args.push(format!("--join-profile={profile}"));
    }
    args
}

fn ukify(mut args: Vec<String>, to: &Path) -> Result<(), String> {
    args.push(format!("--output={}", text(to)));
    run(&args.iter().map(String::as_str).collect::<Vec<_>>())
}

/// `os-release` for an image that only starts snapshots.
fn snapshots_os(version: &str) -> String {
    format!(
        "ID=tessos-snapshots\nNAME=\"TessOS snapshots\"\n\
         PRETTY_NAME=\"TessOS snapshots with Linux {version}\"\nVERSION_ID={version}\n"
    )
}

fn build(root: &Path, to: Option<&Path>) -> Result<(), String> {
    let Some(config) = Config::of(root)? else {
        return Ok(());
    };
    let version = kernel(root).ok_or_else(|| format!("{} has no kernel", root.display()))?;
    let work = std::env::temp_dir().join(format!("tess-boot-{}", std::process::id()));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&work)
        .map_err(|e| format!("can't create {}: {e}", work.display()))?;
    let result = build_in(&work, &config, root, &version, to);
    drop(std::fs::remove_dir_all(&work));
    result
}

fn build_in(
    work: &Path,
    config: &Config,
    root: &Path,
    version: &str,
    to: Option<&Path>,
) -> Result<(), String> {
    let profile = work.join("snapshots.efi");
    ukify(
        vec![
            "/usr/bin/ukify".into(),
            "build".into(),
            "--profile=ID=snapshots\nTITLE=Snapshots".into(),
            format!("--cmdline={}", config.snapshots()),
        ],
        &profile,
    )?;
    let os = format!("@{}", text(&root.join("etc/os-release")));
    let main = image(root, version, &os, &config.normal(), Some(&text(&profile)));
    let images = Path::new(IMAGES);
    std::fs::create_dir_all(images).map_err(|e| format!("can't create {IMAGES}: {e}"))?;
    if let Some(to) = to {
        return replace(to, |new| ukify(main.clone(), new));
    }

    let old = old_kernels(Path::new(SNAPSHOTS), version);
    let name = |version: &str| format!("{OLD_IMAGE}{version}.efi");
    let keep: Vec<String> = old.iter().map(|(version, _)| name(version)).collect();
    remove_images(images, &keep);
    let own = images.join(IMAGE);
    if replace(&own, |new| ukify(main.clone(), new)).is_err() {
        // The partition may be full of images for snapshots, which matter less.
        remove_images(images, &[]);
        replace(&own, |new| ukify(main.clone(), new))?;
    }
    for (version, root) in &old {
        let to = images.join(name(version));
        if to.exists() {
            continue;
        }
        let os = snapshots_os(version);
        let args = image(root, version, &os, &config.snapshots(), None);
        if let Err(e) = replace(&to, |new| ukify(args.clone(), new)) {
            eprintln!("tess-boot: snapshots with Linux {version} can't be started: {e}");
        }
    }
    Ok(())
}

/// Removes the images for snapshots whose names are not in `keep`, and what a failure left.
fn remove_images(images: &Path, keep: &[String]) {
    for entry in std::fs::read_dir(images).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let ours = name.starts_with(OLD_IMAGE) || name.starts_with(IMAGE) && name != IMAGE;
        if ours && !name.ends_with(".back") && !keep.contains(&name) {
            drop(std::fs::remove_file(entry.path()));
        }
    }
}

/// Signs the boot loader of an updated systemd and puts it on the EFI partition.
fn update_loader() -> Result<(), String> {
    if Config::read()?.is_none() {
        return Ok(());
    }
    sign_loader()?;
    let esp = format!("--esp-path={ESP}");
    run(&["/usr/bin/bootctl", "update", &esp, "--graceful"])
}

fn set_tpm(mode: Tpm) -> Result<(), String> {
    let mut config = Config::needed()?;
    if Path::new(IN_SNAPSHOT).exists() {
        return Err("this is a snapshot: restart into the system itself first".into());
    }
    if mode == Tpm::Off {
        if !config.luks.is_empty() {
            run(&[
                "/usr/bin/systemd-cryptenroll",
                "--wipe-slot=tpm2",
                &volume(&config),
            ])?;
        }
    } else {
        let input = std::io::stdin();
        let mut lines = input.lock().lines();
        let mut line = |what: &str| match lines.next() {
            Some(Ok(line)) if !line.is_empty() => Ok(line),
            _ => Err(format!("the {what} is missing")),
        };
        let passphrase = line("disk passphrase")?;
        let pin = (mode == Tpm::Pin).then(|| line("PIN")).transpose()?;
        write_secret(Path::new(PASSPHRASE), &passphrase)?;
        let sealed = seal(&config, pin.as_deref());
        drop(std::fs::remove_file(PASSPHRASE));
        sealed?;
    }
    config.tpm = mode;
    config.sealed = mode != Tpm::Off;
    config.save()?;
    // The unlock screen reads the choice from the initramfs.
    run(&["/usr/bin/mkinitcpio", "-P"])
}

/// After a start on which the TPM kept the key, as a changed firmware makes it do. A PIN is only
/// known to its owner, who sets it again in Settings.
fn renew() -> Result<(), String> {
    let renewed = Config::needed().and_then(|mut config| {
        if config.tpm != Tpm::On || Path::new(IN_SNAPSHOT).exists() {
            return Ok(());
        }
        if let Some(problem) = Machine::read().problem(&config) {
            println!("The TPM gets no key: {problem}.");
            return Ok(());
        }
        seal(&config, None)?;
        config.sealed = true;
        config.save()
    });
    drop(std::fs::remove_file(PASSPHRASE));
    renewed
}

fn volume(config: &Config) -> String {
    format!("/dev/disk/by-uuid/{}", config.luks)
}

/// Gives the TPM a key of the disk, in place of an earlier one. Register 7 holds the state and keys
/// of Secure Boot, and 11 what the image measured, which its signatures vouch for.
fn seal(config: &Config, pin: Option<&str>) -> Result<(), String> {
    if let Some(problem) = Machine::read().problem(config) {
        return Err(problem.into());
    }
    let (unlock, public) = (
        format!("--unlock-key-file={PASSPHRASE}"),
        format!("--tpm2-public-key={}", pcr_public()),
    );
    let volume = volume(config);
    let mut command = vec![
        "/usr/bin/systemd-cryptenroll",
        &unlock,
        "--wipe-slot=tpm2",
        "--tpm2-device=auto",
        "--tpm2-pcrs=7",
        &public,
        "--tpm2-public-key-pcrs=11",
    ];
    if pin.is_some() {
        command.push("--tpm2-with-pin=yes");
    }
    command.push(&volume);
    let environment: Vec<(&str, &str)> = pin.map(|pin| ("NEWPIN", pin)).into_iter().collect();
    run_with(&command, &environment)
}

/// Writes to memory only: `/run` is a tmpfs.
fn write_secret(path: &Path, secret: &str) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("can't write {}: {e}", path.display());
    if let Some(folder) = path.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)
            .map_err(fail)?;
    }
    drop(std::fs::remove_file(path));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(secret.as_bytes()))
        .map_err(fail)
}

/// Lines of fields split by tabs, for the apps.
fn report(config: Option<&Config>, machine: Machine) -> String {
    let word = |on: bool| if on { "yes" } else { "no" };
    let mut lines = vec![
        (
            "loader",
            if config.is_some() {
                "systemd-boot"
            } else {
                "grub"
            },
        ),
        ("secure-boot", word(machine.secure_boot)),
        ("setup-mode", word(machine.setup_mode)),
        ("tpm", word(machine.tpm)),
    ];
    if let Some(config) = config {
        lines.extend([
            ("encrypted", word(!config.luks.is_empty())),
            ("unlock", config.tpm.name()),
            ("sealed", word(config.sealed)),
            ("problem", machine.problem(config).unwrap_or_default()),
        ]);
    }
    lines
        .iter()
        .map(|(key, value)| format!("{key}\t{value}\n"))
        .collect()
}

fn status(config: Option<&Config>, machine: Machine) -> String {
    let secure = match (machine.secure_boot, machine.setup_mode, config) {
        (true, ..) => "on",
        (false, true, Some(_)) => "off, and the firmware takes new keys (sudo tess-boot enroll)",
        _ => "off",
    };
    let Some(config) = config else {
        return format!("Boot loader:  GRUB\nSecure Boot:  {secure}\n");
    };
    let tpm = match (config.tpm, config.sealed, machine.problem(config)) {
        (Tpm::Off, ..) => "off".to_string(),
        (_, true, None) => config.tpm.name().to_string(),
        (_, _, Some(problem)) => format!("waiting: {problem}"),
        (_, false, None) => "waiting for the disk passphrase at the next start".to_string(),
    };
    format!("Boot loader:  systemd-boot\nSecure Boot:  {secure}\nTPM unlock:   {tpm}\n")
}

fn act(action: Action) -> Result<(), String> {
    match action {
        Action::Status => {
            print!("{}", status(Config::read()?.as_ref(), Machine::read()));
            return Ok(());
        }
        Action::Report => {
            print!("{}", report(Config::read()?.as_ref(), Machine::read()));
            return Ok(());
        }
        _ => {}
    }
    let owner = std::fs::metadata("/proc/self").map_err(|e| e.to_string())?;
    if owner.uid() != 0 {
        return Err("run it with sudo".into());
    }
    match action {
        Action::Status | Action::Report => Ok(()),
        Action::Keys => make_keys(),
        Action::Install => install(),
        Action::Forget => {
            if let Err(e) = forget() {
                eprintln!("tess-boot: {e}");
            }
            Ok(())
        }
        Action::Build { root, to } => build(&root, to.as_deref()),
        Action::Loader => update_loader(),
        Action::Enroll => {
            Config::needed()?;
            enroll()
        }
        Action::Tpm { mode } => set_tpm(Tpm::parse(&mode)?),
        Action::Renew => renew(),
    }
}

fn main() -> ExitCode {
    match act(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("tess-boot: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> Config {
        Config {
            options: "cryptdevice=UUID=a-b:root root=/dev/mapper/root".into(),
            luks: "a-b".into(),
            tpm: Tpm::Pin,
            sealed: true,
        }
    }

    const READY: Machine = Machine {
        secure_boot: true,
        setup_mode: false,
        tpm: true,
        measured: true,
    };

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("tess-boot-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        folder
    }

    fn put(path: PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
        std::fs::write(path, text).expect("a file");
    }

    #[test]
    fn the_choices_survive_being_written() {
        assert_eq!(Config::parse(&config().text()), Ok(config()));
        assert!(Config::parse("luks=a\n").is_err(), "no options");
        assert!(Config::parse("options=a\ntpm=maybe\n").is_err());
    }

    #[test]
    fn the_key_is_only_given_to_a_start_that_can_be_trusted() {
        assert_eq!(READY.problem(&config()), None);
        for bad in [
            Machine {
                secure_boot: false,
                ..READY
            },
            Machine {
                tpm: false,
                ..READY
            },
            Machine {
                measured: false,
                ..READY
            },
        ] {
            assert!(bad.problem(&config()).is_some(), "{bad:?}");
        }
        let plain = Config {
            luks: String::new(),
            ..config()
        };
        assert!(READY.problem(&plain).is_some());
        assert!(report(Some(&config()), READY).contains("unlock\tpin\nsealed\tyes\nproblem\t\n"));
        assert!(report(None, READY).starts_with("loader\tgrub\n"));
    }

    #[test]
    fn images_are_signed_and_only_the_first_entry_names_a_subvolume() {
        let config = config();
        let args = image(
            Path::new("/r"),
            "6.1",
            "@/r/etc/os-release",
            &config.normal(),
            Some("p"),
        );
        for wanted in [
            "--linux=/r/boot/vmlinuz-linux",
            "--phases=enter-initrd",
            "--join-profile=p",
            "--secureboot-private-key=/var/lib/sbctl/keys/db/db.key",
        ] {
            assert!(args.iter().any(|arg| arg == wanted), "{wanted}");
        }
        assert!(config.normal().contains(" rootflags=subvol=@ "));
        assert!(!config.snapshots().contains("rootflags"));
        assert!(config.snapshots().contains(" tessos_snapshots=1 "));
    }

    #[test]
    fn each_old_kernel_is_found_once_from_the_newest_snapshot() {
        let base = folder("kernels");
        for (number, version) in [(1, "6.0"), (2, "6.1"), (3, "6.1"), (10, "6.2")] {
            let root = base.join(number.to_string()).join("snapshot");
            put(root.join("boot/vmlinuz-linux"), "");
            put(root.join("boot/initramfs-linux.img"), "");
            put(
                root.join("usr/lib/modules").join(version).join("pkgbase"),
                "linux\n",
            );
            // What a driver built on the system leaves of a removed kernel.
            put(root.join("usr/lib/modules/5.0/updates/a.ko"), "");
        }
        put(base.join("11/info.xml"), "");
        let found = old_kernels(&base, "6.2");
        let versions: Vec<&str> = found.iter().map(|(version, _)| version.as_str()).collect();
        assert_eq!(versions, ["6.1", "6.0"]);
        assert!(found[0].1.ends_with("3/snapshot"));
        std::fs::remove_dir_all(&base).expect("clean");
    }

    #[test]
    fn only_entries_of_systems_that_are_gone_are_removed() {
        let esp = folder("entries");
        for (id, uuid) in [("arch", "gone"), ("other", "here")] {
            put(esp.join(format!("{id}/6.1/linux")), "");
            put(esp.join(format!("{id}/6.1/initrd")), "");
            let conf = format!(
                "title {id}\noptions nvme_load=YES root=UUID={uuid} rw\n\
                 linux /{id}/6.1/linux\ninitrd /{id}/6.1/initrd\n"
            );
            put(esp.join(format!("loader/entries/{id}.conf")), &conf);
        }
        put(
            esp.join("loader/entries/tool.conf"),
            "title Tool\nefi /EFI/tool.efi\n",
        );
        put(esp.join("EFI/tool.efi"), "");
        put(esp.join("EFI/Microsoft/Boot/bootmgfw.efi"), "");
        assert_eq!(
            forget_lost_systems(&esp, |uuid| uuid == "here"),
            ["arch.conf"]
        );
        assert!(!esp.join("arch").exists());
        assert!(esp.join("other/6.1/initrd").exists() && esp.join("EFI/tool.efi").exists());
        assert!(esp.join("EFI/Microsoft/Boot/bootmgfw.efi").exists());
        std::fs::remove_dir_all(&esp).expect("clean");
    }

    #[test]
    fn entries_whose_root_appears_later_are_kept() {
        let esp = folder("locked");
        let later = [
            "rd.luks.uuid=ab",
            "rd.luks.name=ab=root",
            "luks.uuid=ab",
            "cryptdevice=UUID=ab:root",
            "rd.lvm.lv=vg/root",
            "rd.md.uuid=ab",
        ];
        for (n, option) in later.iter().enumerate() {
            put(esp.join(format!("{n}/linux")), "");
            let conf = format!("options {option} root=UUID=inside rw\nlinux /{n}/linux\n");
            put(esp.join(format!("loader/entries/{n}.conf")), &conf);
        }
        assert_eq!(forget_lost_systems(&esp, |_| false), Vec::<String>::new());
        assert!((0..later.len()).all(|n| esp.join(format!("{n}/linux")).exists()));
        std::fs::remove_dir_all(&esp).expect("clean");
    }

    #[test]
    fn only_our_own_firmware_entries_are_replaced() {
        let list = "BootCurrent: 0003\nBootOrder: 0003,0000\n\
                    Boot0000* Windows Boot Manager\tHD(1,GPT,a)/TessOS\n\
                    Boot0003* TessOS\tHD(1,GPT,a)/x\nBoot000A  TessOS\tHD(2,GPT,b)/x\n\
                    Boot0004* TessOS old\tHD(1)\n";
        assert_eq!(firmware_entries(list), ["0003", "000A"]);
    }

    #[test]
    fn unused_images_go_and_the_one_of_a_rollback_stays() {
        let images = folder("images");
        for name in [
            "tessos.efi",
            "tessos.efi.back",
            "tessos.efi.new",
            "tessos-snapshots-6.0.efi",
            "tessos-snapshots-6.1.efi",
            "arch-linux.efi",
        ] {
            put(images.join(name), "");
        }
        remove_images(&images, &["tessos-snapshots-6.1.efi".into()]);
        let mut left: Vec<String> = std::fs::read_dir(&images)
            .expect("a list")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .into_string()
                    .expect("a name")
            })
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "arch-linux.efi",
                "tessos-snapshots-6.1.efi",
                "tessos.efi",
                "tessos.efi.back"
            ]
        );
        std::fs::remove_dir_all(&images).expect("clean");
    }

    /// The installer's hooks before the current one, as `pkg/tess-setup/tess-setup.install` lists.
    const OLD_HOOKS: [&str; 2] = [
        r#"#!/bin/sh
# Partial encryption boots the current kernel and initramfs from EFI.
set -e
mkdir -p /efi/tessos
for file in "$1" "$2"; do
    cp "$file" "/efi/tessos/${file##*/}.new"
    mv "/efi/tessos/${file##*/}.new" "/efi/tessos/${file##*/}"
done
"#,
        r#"#!/bin/sh
# Run by mkinitcpio after each image: the boot menu starts the current system from the EFI
# partition, which is not encrypted, so that the boot screen can ask for the disk passphrase.
# Snapshots keep their own kernel inside the encrypted root.
set -e
mkdir -p /efi/tessos
for file in "$1" "$2"; do
    cp "$file" "/efi/tessos/${file##*/}.new"
    mv "/efi/tessos/${file##*/}.new" "/efi/tessos/${file##*/}"
done
"#,
    ];
    const HOOK: &str = include_str!("../../../installer/files/tessos-esp");

    /// Runs the package's function on `hook` with `new` to replace it with.
    fn update_hook(hook: &Path, new: &Path) {
        let script = include_str!("../../../../pkg/tess-setup/tess-setup.install");
        let status = std::process::Command::new("bash")
            .args([
                "-c",
                &format!("set -e\n{script}\n_tessos_esp \"$1\" \"$2\""),
                "hook",
            ])
            .args([hook, new])
            .status()
            .expect("bash");
        assert!(status.success(), "a package update must go on");
    }

    #[test]
    fn only_an_unchanged_old_hook_is_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let dir = folder("esp-hook");
        let (hook, new) = (dir.join("post/tessos-esp"), dir.join("new"));
        put(new.clone(), HOOK);
        std::fs::create_dir_all(dir.join("post")).expect("post");
        let files = || std::fs::read_dir(dir.join("post")).expect("post").count();
        let read = |file: &Path| std::fs::read_to_string(file).expect("the hook");

        update_hook(&hook, &new);
        assert_eq!(files(), 0, "no hook is made");
        let changed = format!("{}# mine\n", OLD_HOOKS[0]);
        for kept in [changed.as_str(), HOOK] {
            put(hook.clone(), kept);
            update_hook(&hook, &new);
            assert_eq!(read(&hook), kept);
        }
        for old in OLD_HOOKS {
            put(hook.clone(), old);
            // A copy that fails leaves the old hook.
            update_hook(&hook, &dir.join("missing"));
            assert_eq!(read(&hook), old);
            update_hook(&hook, &new);
            assert_eq!(read(&hook), HOOK);
            let mode = std::fs::metadata(&hook).expect("hook").permissions().mode();
            assert_eq!((mode & 0o777, files()), (0o755, 1));
        }
        std::fs::remove_dir_all(&dir).expect("clean");
    }

    #[test]
    fn a_changed_hook_is_listed_for_the_systems_that_have_the_one_before() {
        const CURRENT: &str = "c76081279e694783646e9a6dfee94d4f332fe19d73acdbb5f5f57c1fc90a4b7f";
        let dir = folder("esp-sum");
        put(dir.join("hook"), HOOK);
        let out = std::process::Command::new("sha256sum")
            .arg(dir.join("hook"))
            .output()
            .expect("sha256sum");
        let sum = String::from_utf8_lossy(&out.stdout);
        assert!(
            sum.starts_with(CURRENT),
            "tessos-esp changed: add {CURRENT} to the list in pkg/tess-setup/tess-setup.install, \
             its text to OLD_HOOKS, and put the new sum, {sum}, in CURRENT"
        );
        std::fs::remove_dir_all(&dir).expect("clean");
    }
}
