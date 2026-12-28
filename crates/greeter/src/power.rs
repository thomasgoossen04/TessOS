//! Shutting down and restarting from the login screen, through systemd and logind.

use std::process::Command;

use g1::uic::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Power {
    ShutDown,
    Restart,
}

impl Power {
    pub(crate) fn label(self) -> String {
        match self {
            Power::ShutDown => tr!("Shut down"),
            Power::Restart => tr!("Restart"),
        }
    }

    pub(crate) fn question(self) -> String {
        match self {
            Power::ShutDown => tr!("Shut down this computer?"),
            Power::Restart => tr!("Restart this computer?"),
        }
    }

    pub(crate) fn refused(self) -> String {
        match self {
            Power::ShutDown => tr!("Could not shut down"),
            Power::Restart => tr!("Could not restart"),
        }
    }

    /// The `systemctl` command. It fails instead of asking for a password nobody can type.
    fn args(self) -> [&'static str; 2] {
        let verb = match self {
            Power::ShutDown => "poweroff",
            Power::Restart => "reboot",
        };
        ["--no-ask-password", verb]
    }

    /// Asks logind for it. The error says why it refused.
    pub(crate) fn run(self) -> Result<(), String> {
        run("/usr/bin/systemctl", &self.args())
    }
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    Err(if said.is_empty() {
        out.status.to_string()
    } else {
        said
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_says_why() {
        assert_eq!(run("sh", &["-c", "exit 0"]), Ok(()));
        let refused = run("sh", &["-c", "echo Access denied >&2; exit 1"]);
        assert_eq!(refused, Err("Access denied".into()));
        assert!(run("sh", &["-c", "exit 1"]).is_err());
    }

    #[test]
    fn each_asks_systemctl_for_its_own_thing() {
        assert_eq!(Power::ShutDown.args(), ["--no-ask-password", "poweroff"]);
        assert_eq!(Power::Restart.args(), ["--no-ask-password", "reboot"]);
    }
}
