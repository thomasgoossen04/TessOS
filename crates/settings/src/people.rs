//! The accounts of the computer, read from `/etc/passwd`, `/etc/group` and greetd's config, and
//! the changes to them. The changes run as root through [`Sudo`].

use g1::uic::tr;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use g1::ui::Image;

use crate::admin::{Outcome, Sudo};

const GREETD: &str = "/etc/greetd/config.toml";
/// The pictures, outside the homes, which others can't read.
const PICTURES: &str = "/var/lib/tessos/avatars";
/// The width and height of a picture.
const PICTURE: u32 = 256;
/// The group whose members may use sudo.
pub(crate) const ADMINS: &str = "wheel";

/// A group the page offers as a permission.
pub(crate) struct Permission {
    pub(crate) group: &'static str,
    pub(crate) title: &'static str,
    pub(crate) hint: &'static str,
}

/// Offered where the system has the group.
pub(crate) const PERMISSIONS: [Permission; 5] = [
    Permission {
        group: "systemd-journal",
        title: "System logs",
        hint: "Read the messages of services and other accounts.",
    },
    Permission {
        group: "uucp",
        title: "Serial devices",
        hint: "Boards such as Arduino, modems and USB serial adapters.",
    },
    Permission {
        group: "wireshark",
        title: "Network traffic",
        hint: "Record what goes over the network with Wireshark.",
    },
    Permission {
        group: "libvirt",
        title: "Virtual machines",
        hint: "Manage the system's virtual machines. Gives as much control as an administrator has.",
    },
    Permission {
        group: "docker",
        title: "Docker",
        hint: "Run containers. Gives as much control as an administrator has.",
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Person {
    pub(crate) login: String,
    /// The full name, or empty.
    pub(crate) name: String,
    /// What follows the name in `/etc/passwd`, from its first comma.
    details: String,
    pub(crate) home: String,
    pub(crate) groups: Vec<String>,
}

impl Person {
    pub(crate) fn title(&self) -> &str {
        if self.name.is_empty() {
            &self.login
        } else {
            &self.name
        }
    }

    pub(crate) fn has(&self, group: &str) -> bool {
        self.groups.iter().any(|g| g == group)
    }

    pub(crate) fn is_admin(&self) -> bool {
        self.has(ADMINS)
    }

    /// The first letters of the first and last word of the name.
    pub(crate) fn initials(&self) -> String {
        let mut words = self.title().split_whitespace();
        let first = words.next().and_then(|w| w.chars().next());
        let last = words.next_back().and_then(|w| w.chars().next());
        first
            .into_iter()
            .chain(last)
            .flat_map(char::to_uppercase)
            .collect()
    }

    fn picture(&self) -> PathBuf {
        Path::new(PICTURES).join(format!("{}.png", self.login))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct People {
    pub(crate) list: Vec<Person>,
    /// The login name of who uses the app.
    pub(crate) me: String,
    /// Every group of the system.
    pub(crate) groups: Vec<String>,
    /// Who greetd logs in when the computer starts.
    pub(crate) autologin: Option<String>,
}

impl People {
    pub(crate) fn load() -> People {
        let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
        let uid = std::fs::metadata("/proc/self").map_or(0, |m| m.uid());
        People::parse(
            &read("/etc/passwd"),
            &read("/etc/group"),
            &read(GREETD),
            uid,
        )
    }

    pub(crate) fn parse(passwd: &str, group: &str, greetd: &str, me: u32) -> People {
        let groups: Vec<(&str, Vec<&str>)> = group
            .lines()
            .filter_map(|line| {
                let mut fields = line.split(':');
                let name = fields.next()?;
                Some((name, fields.nth(2)?.split(',').collect()))
            })
            .collect();
        let mut people = People {
            groups: groups.iter().map(|(name, _)| (*name).to_owned()).collect(),
            autologin: autologin(greetd),
            ..People::default()
        };
        for line in passwd.lines() {
            let fields: Vec<&str> = line.split(':').collect();
            let [login, _, uid, _, about, home, shell] = fields[..] else {
                continue;
            };
            let Ok(uid) = uid.parse::<u32>() else {
                continue;
            };
            // As the login screen picks the people it lists.
            if !(1000..60000).contains(&uid) || shell.ends_with("nologin") {
                continue;
            }
            if uid == me {
                people.me = login.to_owned();
            }
            let (name, details) = about.split_at(about.find(',').unwrap_or(about.len()));
            people.list.push(Person {
                login: login.to_owned(),
                name: name.trim().to_owned(),
                details: details.to_owned(),
                home: home.to_owned(),
                groups: groups
                    .iter()
                    .filter(|(_, members)| members.contains(&login))
                    .map(|(name, _)| (*name).to_owned())
                    .collect(),
            });
        }
        people
    }

    pub(crate) fn sample() -> People {
        People::parse(
            "alex:x:1000:1000:Alex Jansen:/home/alex:/usr/bin/bash\n\
             sam:x:1001:1001:Sam:/home/sam:/usr/bin/bash\n",
            "wheel:x:998:alex\nsystemd-journal:x:982:\nuucp:x:986:sam\ndocker:x:970:\n",
            "",
            1000,
        )
    }

    pub(crate) fn find(&self, login: &str) -> Option<&Person> {
        self.list.iter().find(|person| person.login == login)
    }
}

/// Who `[initial_session]` of greetd's config logs in.
fn autologin(config: &str) -> Option<String> {
    let mut inside = false;
    config.lines().map(str::trim).find_map(|line| {
        if line.starts_with('[') {
            inside = line == "[initial_session]";
        }
        let (key, value) = line.split_once('=').filter(|_| inside)?;
        (key.trim() == "user").then(|| value.trim().trim_matches('"').to_owned())
    })
}

/// greetd's config with `user` logged in at the start, or nobody.
fn set_autologin(config: &str, user: Option<&str>) -> String {
    let mut inside = false;
    let kept: Vec<&str> = config
        .lines()
        .filter(|line| {
            if line.trim().starts_with('[') {
                inside = line.trim() == "[initial_session]";
            }
            !inside
        })
        .collect();
    let mut out = format!("{}\n", kept.join("\n").trim_end());
    if let Some(user) = user {
        out += &format!(
            "\n[initial_session]\ncommand = \"tess-greeter session\"\nuser = \"{user}\"\n"
        );
    }
    out
}

/// Why `login` can't be a new login name, if it can't. The installer has the same rule.
pub(crate) fn bad_login(login: &str, people: &People) -> Option<String> {
    let fits = login.starts_with(|c: char| c.is_ascii_lowercase())
        && login.len() <= 32
        && login
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b));
    if !fits {
        Some(tr!(
            "Use up to 32 lowercase letters, digits, - and _, starting with a letter."
        ))
    } else if people.find(login).is_some() || people.groups.iter().any(|g| g == login) {
        Some(tr!("That name is taken."))
    } else {
        None
    }
}

/// The login name offered for a full name.
pub(crate) fn suggest_login(name: &str) -> String {
    let first = name.split_whitespace().next().unwrap_or_default();
    first
        .to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .skip_while(char::is_ascii_digit)
        .take(32)
        .collect()
}

pub(crate) fn bad_name(name: &str) -> Option<String> {
    (name.contains([':', ',']) || name.chars().any(char::is_control) || name.len() > 100)
        .then(|| tr!("A name can't hold colons or commas, or be longer than 100 letters."))
}

pub(crate) fn bad_password(password: &str, again: &str) -> Option<String> {
    if password.is_empty() {
        Some(tr!("Enter a password."))
    } else if password.contains(['\n', '\r', '\0']) {
        Some(tr!("The password can't hold line breaks."))
    } else if password != again {
        Some(tr!("The passwords are not the same."))
    } else {
        None
    }
}

/// The picture of each person that has one.
pub(crate) fn pictures(people: &People) -> Vec<(String, Image)> {
    let decode = |person: &Person| {
        let file = person.picture();
        if !file.is_file() {
            return None;
        }
        let out = Command::new("magick")
            .arg(format!("png:{}", file.display()))
            .args(["-resize", &format!("{PICTURE}x{PICTURE}!")])
            .args(["-depth", "8", "rgba:-"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        (out.stdout.len() == (PICTURE * PICTURE * 4) as usize)
            .then(|| Image::from_rgba(PICTURE, PICTURE, out.stdout))
    };
    people
        .list
        .iter()
        .filter_map(|person| Some((person.login.clone(), decode(person)?)))
        .collect()
}

/// The endings of the pictures an owner can choose, with what ImageMagick calls the format. It is
/// told the format, so a file can't pass for one of its scripts.
pub(crate) const FORMATS: [(&str, &str); 7] = [
    ("png", "png"),
    ("jpg", "jpeg"),
    ("jpeg", "jpeg"),
    ("webp", "webp"),
    ("avif", "avif"),
    ("gif", "gif"),
    ("bmp", "bmp"),
];

/// Cuts the middle square out of `file` and writes it to `to`.
fn crop(file: &Path, to: &Path) -> Result<(), String> {
    let ending = file.extension().unwrap_or_default().to_string_lossy();
    let (_, format) = FORMATS
        .into_iter()
        .find(|(known, _)| ending.eq_ignore_ascii_case(known))
        .ok_or(tr!("Choose a PNG, JPEG, WebP, AVIF, GIF or BMP picture."))?;
    let size = format!("{PICTURE}x{PICTURE}");
    let out = Command::new("magick")
        .arg(format!("{format}:{}[0]", file.display()))
        .args(["-auto-orient", "-strip", "-resize", &format!("{size}^")])
        .args(["-gravity", "center", "-extent", &size])
        .arg(format!("png:{}", to.display()))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| tr!("can't read the picture: {e}", e = e))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(tr!("The picture can't be read."))
    }
}

pub(crate) fn set_picture(sudo: &Sudo, person: &Person, file: &Path) -> Outcome {
    let name = format!("tess-avatar-{}.png", std::process::id());
    let cropped = std::env::temp_dir().join(name);
    let from = cropped.to_string_lossy().into_owned();
    let to = person.picture().to_string_lossy().into_owned();
    let result = crop(file, &cropped)
        .and_then(|()| sudo.run("/usr/bin/install", &["-D", "-m", "644", &from, &to]));
    drop(std::fs::remove_file(&cropped));
    result.map(|()| tr!("{title} has a new picture.", title = person.title()))
}

pub(crate) fn remove_picture(sudo: &Sudo, person: &Person) -> Outcome {
    let file = person.picture().to_string_lossy().into_owned();
    sudo.run("/usr/bin/rm", &["-f", "--", &file])?;
    Ok(tr!("{title} has no picture.", title = person.title()))
}

pub(crate) fn set_name(sudo: &Sudo, person: &Person, name: &str) -> Outcome {
    let about = format!("{name}{}", person.details);
    sudo.run(
        "/usr/bin/usermod",
        &["--comment", &about, "--", &person.login],
    )?;
    Ok(tr!("The name is changed."))
}

/// Puts the person in `group` or takes them out.
pub(crate) fn set_group(sudo: &Sudo, person: &Person, group: &str, on: bool) -> Outcome {
    let change = if on { "--add" } else { "--delete" };
    sudo.run("/usr/bin/gpasswd", &[change, &person.login, group])?;
    Ok(tr!(
        "Changed. It counts from {title}'s next login.",
        title = person.title()
    ))
}

pub(crate) fn log_in_at_start(sudo: &Sudo, user: Option<&str>) -> Outcome {
    let config = std::fs::read_to_string(GREETD)
        .map_err(|e| tr!("can't read {GREETD}: {e}", GREETD = GREETD, e = e))?;
    sudo.write_file(GREETD, &set_autologin(&config, user))?;
    Ok(match user {
        Some(_) => tr!("The computer starts without the login screen."),
        None => tr!("The computer starts with the login screen."),
    })
}

pub(crate) fn set_password(sudo: &Sudo, login: &str, password: &str) -> Outcome {
    sudo.feed("/usr/bin/chpasswd", &[], &format!("{login}:{password}\n"))?;
    Ok(tr!("The password is changed."))
}

/// Changes the password of who uses the app, which needs the one they have but no administrator.
pub(crate) fn change_own_password(current: &str, password: &str) -> Outcome {
    let failed = |e: std::io::Error| tr!("can't run passwd: {e}", e = e);
    let mut child = Command::new("/usr/bin/passwd")
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    if let Some(mut stdin) = child.stdin.take() {
        // It fails when passwd has refused already, which its status tells.
        drop(write!(stdin, "{current}\n{password}\n{password}\n"));
    }
    let out = child.wait_with_output().map_err(failed)?;
    if out.status.success() {
        return Ok(tr!("Your password is changed."));
    }
    let said = String::from_utf8_lossy(&out.stderr);
    let refused = said.lines().find(|line| {
        ["BAD PASSWORD", "longer password", "already used"]
            .iter()
            .any(|why| line.contains(why))
    });
    Err(refused.map_or_else(
        || tr!("The password is unchanged. Check your current password."),
        |line| line.trim().to_owned(),
    ))
}

#[derive(Debug, Clone, Default)]
pub(crate) struct NewPerson {
    pub(crate) login: String,
    pub(crate) name: String,
    pub(crate) password: String,
    pub(crate) admin: bool,
}

pub(crate) fn create(sudo: &Sudo, new: &NewPerson) -> Outcome {
    let home = format!("/home/{}", new.login);
    // Its files would belong to somebody else, and undoing a failure would delete them.
    if Path::new(&home).symlink_metadata().is_ok() {
        return Err(tr!(
            "{home} is there already. Move it away or use another login name.",
            home = home
        ));
    }
    let mut args = vec!["--create-home", "--comment", &new.name];
    if new.admin {
        args.extend(["--groups", ADMINS]);
    }
    args.extend(["--", &new.login]);
    sudo.run("/usr/bin/useradd", &args)?;
    if let Err(e) = set_password(sudo, &new.login, &new.password) {
        sudo.run("/usr/bin/userdel", &["--remove", "--", &new.login])
            .map_err(|undo| {
                tr!(
                    "{e} The account is there without a password: {undo}",
                    e = e,
                    undo = undo
                )
            })?;
        return Err(e);
    }
    Ok(tr!("{login} can log in.", login = new.login))
}

/// Deletes the account, and its home with `files`.
pub(crate) fn delete(sudo: &Sudo, person: &Person, files: bool, autologin: bool) -> Outcome {
    let service = format!("tess-strata@{}.service", person.login);
    let enabled = Path::new("/etc/systemd/system/multi-user.target.wants").join(&service);
    if enabled.symlink_metadata().is_ok() {
        sudo.run("/usr/bin/systemctl", &["disable", "--now", &service])?;
    }
    // First, or greetd would try to log in somebody who is gone.
    if autologin {
        log_in_at_start(sudo, None)?;
    }
    let mut args = vec!["--", person.login.as_str()];
    if files {
        args.insert(0, "--remove");
    }
    sudo.run("/usr/bin/userdel", &args)?;
    remove_picture(sudo, person)?;
    Ok(if files {
        tr!(
            "{title} and their files are deleted.",
            title = person.title()
        )
    } else {
        tr!(
            "{title} is deleted. Their files are still in {home}.",
            title = person.title(),
            home = person.home
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_are_read_with_their_groups() {
        let people = People::parse(
            "root:x:0:0::/root:/usr/bin/bash\n\
             alex:x:1000:1000:Alex de Vries,Room 2,,:/home/alex:/usr/bin/bash\n\
             sam:x:1001:1001::/home/sam:/usr/bin/fish\n\
             svc:x:1002:1002::/:/usr/bin/nologin\n",
            "wheel:x:998:alex,other\nuucp:x:986:\nsam:x:1001:\n",
            "[default_session]\nuser = \"greeter\"\n\n[initial_session]\nuser = \"alex\"\n",
            1001,
        );
        assert_eq!(people.me, "sam");
        assert_eq!(people.autologin.as_deref(), Some("alex"));
        let [alex, sam] = &people.list[..] else {
            panic!("{:?}", people.list);
        };
        assert_eq!(
            (alex.title(), alex.details.as_str()),
            ("Alex de Vries", ",Room 2,,")
        );
        assert_eq!(alex.initials(), "AV");
        assert!(alex.is_admin() && !sam.is_admin());
        assert_eq!((sam.title(), sam.initials().as_str()), ("sam", "S"));
    }

    #[test]
    fn logging_in_at_the_start_leaves_the_rest_of_the_config() {
        let config = "[terminal]\nvt = 1\n\n[default_session]\nuser = \"greeter\"\n";
        let alex = set_autologin(config, Some("alex"));
        assert_eq!(autologin(&alex).as_deref(), Some("alex"));
        let sam = set_autologin(&alex, Some("sam"));
        assert_eq!(autologin(&sam).as_deref(), Some("sam"));
        assert_eq!(set_autologin(&sam, None), config);
        assert_eq!(autologin(config), None);
    }

    #[test]
    fn names_that_would_break_a_file_are_refused() {
        let people = People::sample();
        for login in ["", "Sam", "-x", "1a", "a b", "a:b", "sam", "docker"] {
            assert!(bad_login(login, &people).is_some(), "{login}");
        }
        assert_eq!(bad_login("robin-2", &people), None);
        assert_eq!(suggest_login("Zoë van Dam"), "zo");
        assert_eq!(suggest_login("3Robin"), "robin");
        assert!(bad_name("a:b").is_some() && bad_name("a\nb").is_some());
        assert_eq!(bad_name("Zoë van Dam"), None);
        assert!(bad_password("a", "b").is_some() && bad_password("a\nb", "a\nb").is_some());
        assert_eq!(bad_password("a:b c", "a:b c"), None);
    }
}
