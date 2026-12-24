//! `tess-code add-device`: sets `tess-code-executor` up on a device. It uses the owner's own way in with
//! ssh once, which may ask for a password, to install the program and a key that can only start it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tess_code_executor::protocol::{Info, Request};

use crate::devices::{CONNECT, ask, client, dial, hello, is_address, ssh};
use crate::project::slug;

const EXECUTOR: &str = "tess-code-executor";
/// Where the source is on an installed TessOS.
const SOURCE: &str = "/usr/share/tessos/source";
/// Written by a key that can do more than it should.
const MARK: &str = "tess-code-can-run-anything";

fn say(text: &str) {
    drop(writeln!(std::io::stdout(), "{text}"));
}

/// The owner's own way into the device. All calls share one connection, so that a password is asked
/// for once.
struct Way {
    address: String,
    /// The folder with the socket of the shared connection.
    dir: PathBuf,
    is_windows: bool,
}

impl Way {
    fn command(&self) -> Command {
        let mut command = Command::new("ssh");
        for option in [
            "ControlMaster=auto",
            "ControlPersist=60",
            "ForwardAgent=no",
            "ClearAllForwardings=yes",
            "RemoteCommand=none",
        ] {
            command.args(["-o", option]);
        }
        let socket = self.dir.join("ssh");
        command.arg("-o");
        command.arg(format!("ControlPath={}", socket.display()));
        command.arg("-T");
        command
    }

    /// Runs `words` there and returns what they write; errors and questions go to the terminal.
    fn run(&self, words: &str, input: Stdio) -> Result<String, String> {
        let output = self
            .command()
            .args(["--", &self.address, words])
            .stdin(input)
            .stderr(Stdio::inherit())
            .output()
            .map_err(|e| format!("can't run ssh: {e}"))?;
        let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if output.status.success() {
            Ok(text)
        } else {
            Err(format!(
                "That failed on the device ({}). {text}",
                output.status
            ))
        }
    }

    /// `script` for the shell of the device's system, whatever the owner's shell there is. On Windows it
    /// starts in the owner's folder and can't have quotes, which cmd and PowerShell read differently.
    fn script(&self, script: &str) -> String {
        if self.is_windows {
            format!("cmd /d /c \"cd /d %USERPROFILE% && {script}\"")
        } else {
            format!("/bin/sh -c '{}'", script.replace('\'', r"'\''"))
        }
    }

    fn sh(&self, script: &str) -> Result<String, String> {
        self.run(&self.script(script), Stdio::null())
    }

    fn send(&self, script: &str, file: &Path) -> Result<String, String> {
        let file = std::fs::File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
        self.run(&self.script(script), file.into())
    }
}

impl Drop for Way {
    fn drop(&mut self) {
        let mut end = self.command();
        end.args(["-O", "exit", "--", &self.address])
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        drop(end.status());
        drop(std::fs::remove_dir_all(&self.dir));
    }
}

fn way(address: &str) -> Result<Way, String> {
    // Short, because the path of a socket is.
    let runtime =
        std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let dir = runtime.join(format!("tess-code-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
    Ok(Way {
        address: address.into(),
        dir,
        is_windows: false,
    })
}

/// The system and processor of the device, as Rust names them.
fn system(way: &mut Way) -> Result<(String, String), String> {
    // Every shell knows this one: cmd repeats it and PowerShell answers with a drive.
    let home = way.run("echo $HOME", Stdio::null())?;
    way.is_windows = !home.starts_with('/');
    if !way.is_windows {
        let text = way.run("uname -sm", Stdio::null())?;
        let (os, arch) = text
            .split_once(' ')
            .ok_or_else(|| format!("There is no executor for {text}."))?;
        let os = match os {
            "Linux" => "linux",
            "Darwin" => "macos",
            other => return Err(format!("There is no executor for {other}.")),
        };
        let arch = if arch == "arm64" { "aarch64" } else { arch };
        return Ok((os.into(), arch.into()));
    }
    let arch = way.sh("echo %PROCESSOR_ARCHITECTURE%")?;
    let arch = match arch.trim() {
        "ARM64" => "aarch64",
        "AMD64" => "x86_64",
        other => return Err(format!("There is no executor for Windows on {other}.")),
    };
    Ok(("windows".into(), arch.into()))
}

fn source() -> Result<PathBuf, String> {
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    [checkout, SOURCE.into()]
        .into_iter()
        .find(|root| root.join("crates/code-executor").is_dir() && root.join("g1").is_dir())
        .ok_or_else(|| format!("The source of the executor isn't in {SOURCE}."))
}

/// The manifest of TessOS with only the executor in it, which needs nothing but g1.
fn manifest(text: &str) -> String {
    let mut section = "";
    text.lines()
        .filter(|line| {
            if line.starts_with('[') {
                section = line;
            }
            let is_dependency = section == "[workspace.dependencies]" && line.contains('=');
            !is_dependency || line.starts_with("g1 = ")
        })
        .map(|line| {
            if line.starts_with("members = ") {
                "members = [\"crates/code-executor\"]\n".to_owned()
            } else {
                format!("{line}\n")
            }
        })
        .collect()
}

/// Packs what the executor is built from into `to`.
fn pack(to: &Path) -> Result<(), String> {
    let root = source()?;
    let dir = to.with_extension("d");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let text = std::fs::read_to_string(root.join("Cargo.toml"))
        .map_err(|e| format!("can't read the source: {e}"))?;
    std::fs::write(dir.join("Cargo.toml"), manifest(&text)).map_err(|e| e.to_string())?;
    let status = Command::new("tar")
        .args(["--exclude=target", "--exclude=.git", "--exclude=.agents"])
        .args(["--exclude=.claude", "--exclude=CLAUDE.md", "-czf"])
        .arg(to)
        .arg("-C")
        .arg(&dir)
        .arg("Cargo.toml")
        .arg("-C")
        .arg(&root)
        .args(["Cargo.lock", "g1", "crates/code-executor"])
        .status()
        .map_err(|e| format!("can't run tar: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("The source can't be packed.".into())
    }
}

/// Puts the executor on the device and returns the command that runs it there.
fn deliver(way: &Way, os: &str, arch: &str) -> Result<String, String> {
    let own = std::env::current_exe()
        .ok()
        .map(|program| program.with_file_name(EXECUTOR))
        .filter(|program| program.is_file());
    if (os, arch) == (std::env::consts::OS, std::env::consts::ARCH)
        && let Some(own) = own
    {
        say("Copying the executor…");
        let to = "\"$HOME/.tess-code/incoming\"";
        way.send(
            &format!("umask 077; mkdir -p ~/.tess-code && cat > {to} && chmod 700 {to}"),
            &own,
        )?;
        // It may need a newer system than the device has.
        if way.sh(&format!("{to} --version")).is_ok() {
            return Ok(to.into());
        }
    }
    say("Sending the source of the executor…");
    let packed = way.dir.join("source.tar.gz");
    pack(&packed)?;
    if way.is_windows {
        let dir = r".tess-code\source";
        way.send(
            &format!("(if not exist {dir} mkdir {dir}) & tar -xzf - -C {dir}"),
            &packed,
        )?;
        say("Building it there, which takes some minutes the first time…");
        way.sh(&format!("cd {dir} && cargo build --release"))
            .map_err(needs_rust)?;
        return Ok(format!(r"{dir}\target\release\{EXECUTOR}.exe"));
    }
    let dir = "\"$HOME/.tess-code/source\"";
    way.send(
        &format!("umask 077; mkdir -p {dir} && tar -xzf - -C {dir}"),
        &packed,
    )?;
    say("Building it there, which takes some minutes the first time…");
    way.sh(&format!(
        "PATH=\"$HOME/.cargo/bin:$PATH:/opt/homebrew/bin:/usr/local/bin\"; cd {dir} && cargo build \
         --release"
    ))
    .map_err(needs_rust)?;
    Ok(format!("{dir}/target/release/{EXECUTOR}"))
}

fn needs_rust(error: String) -> String {
    format!("{error}\nThe device needs Rust to build the executor: https://rustup.rs")
}

/// Makes the key for a device, which exists nowhere else, and returns its public half without the type.
fn make_key(dir: &Path) -> Result<String, String> {
    let key = dir.join("key");
    if !key.exists() {
        std::fs::create_dir_all(dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
        let made = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "tess-code", "-f"])
            .arg(&key)
            .status()
            .map_err(|e| format!("can't run ssh-keygen: {e}"))?;
        if !made.success() {
            return Err("ssh-keygen can't make a key.".into());
        }
    }
    let public = std::fs::read_to_string(dir.join("key.pub"))
        .map_err(|e| format!("can't read the key: {e}"))?;
    let body = public.split_whitespace().nth(1);
    body.map(str::to_owned)
        .ok_or_else(|| "The key has no public half.".into())
}

/// Tries to run another command with the key. The device has to ignore it.
fn check_key(key: &Path, address: &str) -> Result<(), String> {
    let output = ssh(key, address, &format!("echo {MARK}"))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't run ssh: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    if text.contains(MARK) {
        return Err("The device's SSH server lets the key run any command.".into());
    }
    let errors = String::from_utf8_lossy(&output.stderr);
    if errors.contains("Permission denied") {
        return Err(format!("The device refuses the key: {}", errors.trim()));
    }
    Ok(())
}

/// Sets up the device `name`, or sets it up again. `root` is the folder of all devices.
pub(crate) fn add(root: &Path, name: &str, address: &str) -> Result<(), String> {
    if name.is_empty() || slug(name) != name {
        return Err("The name can have letters, numbers, - and _.".into());
    }
    if !is_address(address) {
        return Err(format!("{address} is no address for ssh."));
    }
    let client = client(root)?;
    let dir = root.join(name);
    let public = make_key(&dir)?;
    say(&format!("Connecting to {address} with your own access…"));
    let mut way = way(address)?;
    let (os, arch) = system(&mut way)?;
    say(&format!("It runs {os} on {arch}."));
    let program = deliver(&way, &os, &arch)?;
    say("Installing it…");
    let install = format!("{program} install --client {client} --key {public}");
    way.sh(&install)?;
    if !way.is_windows {
        drop(way.sh("rm -f ~/.tess-code/incoming"));
    }
    say("Checking that its key can do nothing else…");
    let key = dir.join("key");
    if let Err(error) = check_key(&key, address) {
        way.sh(&format!("{program} uninstall --client {client}"))?;
        return Err(format!("{error} It was removed again."));
    }
    let connect = ssh(&key, address, CONNECT);
    let programs = vec!["git".into()];
    let (conn, info): (_, Info) = dial(connect, &hello(client, false, programs))?;
    conn.close();
    std::fs::write(dir.join("address"), format!("{address}\n"))
        .map_err(|e| format!("can't save the device: {e}"))?;
    say(&format!(
        "{name} is ready: {}, executor {}.",
        info.system(),
        info.version
    ));
    Ok(())
}

/// The address a device was set up with.
pub(crate) fn address(root: &Path, name: &str) -> Result<String, String> {
    std::fs::read_to_string(root.join(name).join("address"))
        .map(|address| address.trim().to_owned())
        .map_err(|_| format!("There is no device {name}."))
}

/// Takes the key off the device and forgets it here. With `only_here` the device isn't asked.
pub(crate) fn remove(root: &Path, name: &str, only_here: bool) -> Result<(), String> {
    let address = address(root, name)?;
    let client = client(root)?;
    if !only_here {
        let connect = ssh(&root.join(name).join("key"), &address, CONNECT);
        let forgotten = dial(connect, &hello(client.clone(), false, Vec::new()))
            .and_then(|(conn, _)| ask::<()>(&conn, &Request::Forget));
        if let Err(error) = forgotten {
            say(&format!(
                "What was sent there stays in ~/.tess-code/work: {error}"
            ));
        }
        say(&format!("Connecting to {address} with your own access…"));
        let mut way = way(&address)?;
        system(&mut way)?;
        let program = if way.is_windows {
            format!(r".tess-code\bin\{EXECUTOR}.exe")
        } else {
            format!("\"$HOME/.tess-code/bin/{EXECUTOR}\"")
        };
        way.sh(&format!("{program} uninstall --client {client}"))
            .map_err(|e| format!("{e}\nTo forget it only here, add --only-here."))?;
    }
    std::fs::remove_dir_all(root.join(name)).map_err(|e| format!("can't forget {name}: {e}"))?;
    say(&format!("{name} is removed."));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_source_that_is_sent_has_only_the_executor() {
        let root = source().expect("source");
        let text = std::fs::read_to_string(root.join("Cargo.toml")).expect("manifest");
        let reduced = manifest(&text);
        assert!(reduced.contains("members = [\"crates/code-executor\"]\n"));
        assert!(reduced.contains("\ng1 = ") && !reduced.contains("tess-ui"));
        assert!(!reduced.contains("rustls"));
        assert!(reduced.contains("[workspace.lints") && reduced.contains("exclude = [\"g1\"]"));
    }

    #[test]
    fn a_script_reaches_the_shell_of_the_system() {
        let mut way = Way {
            address: "x".into(),
            dir: std::env::temp_dir().join("tess-code-no-such-folder"),
            is_windows: false,
        };
        assert_eq!(way.script("echo 'a'"), r"/bin/sh -c 'echo '\''a'\'''");
        way.is_windows = true;
        assert_eq!(
            way.script("echo a"),
            "cmd /d /c \"cd /d %USERPROFILE% && echo a\""
        );
    }
}
