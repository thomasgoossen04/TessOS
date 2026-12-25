//! Bitwarden's official client, which does all the cryptography and talks to the server. It keeps
//! an encrypted copy of the vault, and opens it for whoever has the session key that logging in or
//! unlocking gives.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use g1::app::{DeJson, SerJson};
use g1::ipc::Message;

use crate::agent;
use crate::conf::{Conf, NEVER};
use crate::passkey::{self, Passkey};

const PROGRAM: &str = "/usr/lib/tessos/bw";
/// The authorities the computer trusts. The client only knows its own without this, and not the one
/// of a server on this computer.
const AUTHORITIES: &str = "/etc/ssl/certs/ca-certificates.crt";
/// The client reads a password from the first line of a file, which keeps it out of its arguments.
const PASSWORD: [&str; 2] = ["--passwordfile", "/dev/stdin"];

/// Why something didn't happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stop {
    /// The vault is locked.
    Locked,
    /// The account has two-step login, so the server wants a code as well.
    Code,
    /// The server no longer knows this computer.
    LoggedOut,
    Failed(String),
}

impl From<String> for Stop {
    fn from(error: String) -> Stop {
        Stop::Failed(error)
    }
}

/// What the client meant with its error.
fn explain(stderr: &str) -> Stop {
    // Traces are indented, and it logs more than the error itself.
    let noise = [
        "Unable to fetch ServerConfig",
        "Could not find",
        "ERROR ",
        "}",
    ];
    let said = stderr
        .lines()
        .filter(|line| !line.starts_with(' ') && !noise.iter().any(|n| line.starts_with(n)))
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or("Bitwarden's client failed.");
    let has = |text: &str| said.contains(text);
    let meant = if has("Code is required") || has("No provider selected") {
        return Stop::Code;
    } else if has("You are not logged in") {
        return Stop::LoggedOut;
    } else if has("Username or password is incorrect") {
        "The email address or the master password is wrong."
    } else if has("decryption operation failed")
        || has("not the expected type")
        || has("Invalid master password")
    {
        "The master password is wrong."
    } else if has("Invalid TOTP code") || has("Two-step token is invalid") {
        "The code is wrong or too old."
    } else if has("client_id or client_secret") || has("Incorrect client") {
        "The API key is wrong."
    } else if has("certificate") {
        "This computer doesn't trust the certificate of the server."
    } else if has("FetchError") {
        "The server can't be reached. Check the address and your connection."
    } else if has("\"statusCode\":404") {
        "There is no Bitwarden or Vaultwarden at this address."
    } else if has("update your app") {
        "The server wants a newer client than this version of TessOS has."
    } else if has("Too many") || has("\"statusCode\":429") {
        "The server wants fewer attempts. Wait a minute and try again."
    } else {
        said
    };
    Stop::Failed(meant.into())
}

/// The client with its folder, which is apart from the one of a `bw` the owner uses.
#[derive(Debug, Clone)]
pub(crate) struct Client {
    folder: PathBuf,
}

/// What proves to the server who is there.
#[derive(Debug, Clone, Default)]
pub(crate) struct Proof {
    pub(crate) password: String,
    /// The two-step login method and its code. Without a code the server sends one, if the method
    /// is email.
    pub(crate) step: Option<(u8, String)>,
    /// `client_id` and `client_secret`, for the servers of Bitwarden.
    pub(crate) api_key: Option<(String, String)>,
}

#[derive(DeJson)]
#[nserde(crate = "g1::app::nanoserde")]
struct Status {
    #[nserde(rename = "userEmail", default)]
    email: Option<String>,
}

impl Client {
    pub(crate) fn new(home: &Path) -> Client {
        Client {
            folder: home.join(".local/share/tessos/vault-client"),
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(PROGRAM);
        command
            .arg("--nointeraction")
            .args(args)
            .env("BITWARDENCLI_APPDATA_DIR", &self.folder)
            .env("NODE_EXTRA_CA_CERTS", AUTHORITIES)
            .env_remove("NODE_OPTIONS")
            .env_remove("BW_SESSION");
        command
    }

    fn run(&self, args: &[&str], input: &str) -> Result<String, Stop> {
        output(self.command(args), input)
    }

    /// Runs a command that needs the vault open.
    fn open(&self, session: &str, args: &[&str], input: &str) -> Result<String, Stop> {
        let mut command = self.command(args);
        // Only programs of the owner can read the environment of another one.
        command.env("BW_SESSION", session);
        output(command, input)
    }

    /// Logs in and returns the session key. The account that was there stays until this works.
    pub(crate) fn login(&self, conf: &mut Conf, proof: &Proof) -> Result<String, Stop> {
        // Kept between attempts, so that the server doesn't see a new device each time.
        let next = Client {
            folder: self.folder.with_extension("new"),
        };
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&next.folder)
            .map_err(|e| format!("can't make {}: {e}", next.folder.display()))?;
        // Fails if an attempt didn't get as far as logging in, which is as good.
        drop(next.run(&["logout"], ""));
        next.run(&["config", "server", conf.address()], "")?;
        let session = match &proof.api_key {
            Some((id, secret)) => {
                let mut command = next.command(&["login", "--apikey"]);
                command
                    .env("BW_CLIENTID", id)
                    .env("BW_CLIENTSECRET", secret);
                output(command, "")?;
                let status: Status = read(&next.run(&["status"], "")?)?;
                conf.email = status.email.unwrap_or_default();
                next.unlock(&proof.password)?
            }
            None => {
                let mut args = vec!["login", "--raw"];
                args.extend(PASSWORD);
                let method;
                if let Some((number, code)) = &proof.step {
                    method = number.to_string();
                    args.extend(["--method", &method]);
                    if !code.is_empty() {
                        args.extend(["--code", code]);
                    }
                }
                args.extend(["--", &conf.email]);
                key(next.run(&args, &format!("{}\n", proof.password))?)?
            }
        };
        agent::lock()?;
        self.remove()?;
        std::fs::rename(&next.folder, &self.folder)
            .map_err(|e| format!("can't keep the login: {e}"))?;
        Ok(session)
    }

    /// Opens the vault and returns the session key. This works without the server as well.
    pub(crate) fn unlock(&self, password: &str) -> Result<String, Stop> {
        let mut args = vec!["unlock", "--raw"];
        args.extend(PASSWORD);
        key(self.run(&args, &format!("{password}\n"))?)
    }

    /// Where the session key is while the owner never wants to be asked for the password. It goes
    /// with the account.
    fn key_file(&self) -> PathBuf {
        self.folder.join("session-key")
    }

    /// Keeps the key if the vault is to stay open for longer than this session.
    pub(crate) fn keep_or_forget(&self, session: &str, lock_after: u64) -> Result<(), String> {
        if lock_after == NEVER {
            self.keep_key(session)
        } else {
            self.forget_key()
        }
    }

    fn keep_key(&self, session: &str) -> Result<(), String> {
        self.forget_key()?;
        let path = self.key_file();
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .and_then(|mut file| file.write_all(session.as_bytes()))
            .map_err(|e| format!("can't keep the vault open: {}: {e}", path.display()))
    }

    pub(crate) fn kept_key(&self) -> Option<String> {
        std::fs::read_to_string(self.key_file()).ok()
    }

    pub(crate) fn forget_key(&self) -> Result<(), String> {
        let path = self.key_file();
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("can't remove {}: {e}", path.display()))
            }
            _ => Ok(()),
        }
    }

    /// Forgets the account and its copy of the vault on this computer.
    pub(crate) fn remove(&self) -> Result<(), String> {
        match std::fs::remove_dir_all(&self.folder) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("can't remove {}: {e}", self.folder.display()))
            }
            _ => Ok(()),
        }
    }

    /// Everything in the vault, with its secrets.
    pub(crate) fn list(&self, session: &str) -> Result<Vec<Entry>, Stop> {
        read(&self.open(session, &["list", "items"], "")?)
    }

    pub(crate) fn sync(&self, session: &str) -> Result<(), Stop> {
        self.open(session, &["sync"], "").map(drop)
    }

    pub(crate) fn code(&self, session: &str, id: &str) -> Result<String, Stop> {
        let code = self.open(session, &["get", "totp", "--", id], "")?;
        Ok(code.trim().into())
    }

    pub(crate) fn add(&self, session: &str, new: &NewLogin) -> Result<(), Stop> {
        let json = base64(new.json()?.as_bytes());
        self.open(session, &["create", "item"], &json).map(drop)
    }

    fn item(&self, session: &str, id: &str) -> Result<(String, Entry), Stop> {
        let json = self.open(session, &["get", "item", "--", id], "")?;
        let entry = read(&json)?;
        Ok((json, entry))
    }

    fn set_passkeys(
        &self,
        session: &str,
        (json, entry): (String, Entry),
        passkeys: &Vec<Passkey>,
    ) -> Result<(), Stop> {
        let changed = passkey::with_passkeys(&json, passkeys)
            .ok_or_else(|| "This item is no login.".to_owned())?;
        let changed = base64(changed.as_bytes());
        self.open(session, &["edit", "item", "--", &entry.id], &changed)
            .map(drop)
    }

    /// Saves a passkey in the login `id`, or in a new one.
    pub(crate) fn add_passkey(
        &self,
        session: &str,
        passkey: &Passkey,
        id: Option<&str>,
    ) -> Result<(), Stop> {
        let passkeys = vec![passkey.clone()];
        let Some(id) = id else {
            let login = NewLogin::for_passkey(passkey).entry().serialize_json();
            let json = passkey::with_passkeys(&login, &passkeys)
                .ok_or_else(|| "can't write the login".to_owned())?;
            let json = base64(json.as_bytes());
            return self.open(session, &["create", "item"], &json).map(drop);
        };
        let item = self.item(session, id)?;
        if !item.1.passkeys().is_empty() {
            // Bitwarden's apps show and use only the first one of a login.
            return Err(Stop::Failed("This login has a passkey already.".into()));
        }
        self.set_passkeys(session, item, &passkeys)
    }

    /// Counts a signature of a passkey in the login `id`, and returns how many there are.
    pub(crate) fn count_passkey(
        &self,
        session: &str,
        passkey: &Passkey,
        id: &str,
    ) -> Result<u32, Stop> {
        let item = self.item(session, id)?;
        let mut passkeys = item.1.passkeys().to_vec();
        let mut found = passkeys.iter_mut().filter(|p| p.id == passkey.id);
        let one = found
            .next()
            .ok_or_else(|| "This passkey is gone.".to_owned())?;
        let count = one.count().saturating_add(1);
        one.counter = count.to_string();
        self.set_passkeys(session, item, &passkeys)?;
        Ok(count)
    }

    /// A new random password. The client makes it, because it has a cryptographic source of
    /// randomness.
    pub(crate) fn generate(&self) -> Result<String, Stop> {
        let made = self.run(&["generate", "-ulns", "--length", "20"], "")?;
        Ok(made.trim_end().into())
    }
}

fn output(mut command: Command, input: &str) -> Result<String, Stop> {
    let failed = |e: std::io::Error| Stop::Failed(format!("can't run Bitwarden's client: {e}"));
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    if let Some(mut stdin) = child.stdin.take() {
        // A client that stopped without reading says why.
        drop(stdin.write_all(input.as_bytes()));
    }
    let output = child.wait_with_output().map_err(failed)?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    Err(explain(&String::from_utf8_lossy(&output.stderr)))
}

fn read<T: DeJson>(json: &str) -> Result<T, Stop> {
    // The error of the parser can quote the vault.
    DeJson::deserialize_json(json)
        .map_err(|_| Stop::Failed("can't read what Bitwarden's client says".into()))
}

fn key(output: String) -> Result<String, Stop> {
    match output.trim() {
        "" => Err(Stop::Failed("Bitwarden's client gave no key.".into())),
        key => Ok(key.into()),
    }
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let bits = chunk
            .iter()
            .chain([0, 0].iter())
            .take(3)
            .fold(0, |bits, byte| bits << 8 | usize::from(*byte));
        for n in 0..4 {
            text.push(if n > chunk.len() {
                '='
            } else {
                char::from(DIGITS[bits >> (18 - 6 * n) & 63])
            });
        }
    }
    text
}

/// One thing in the vault, without its secrets.
#[derive(Debug, Clone, Default, PartialEq, Message)]
pub(crate) struct Item {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) user: String,
    pub(crate) uris: Vec<String>,
    pub(crate) kind: Kind,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Message)]
pub(crate) enum Kind {
    #[default]
    Login,
    Note,
    Card,
    Identity,
    SshKey,
}

impl Kind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Login => "Login",
            Kind::Note => "Note",
            Kind::Card => "Card",
            Kind::Identity => "Identity",
            Kind::SshKey => "SSH key",
        }
    }
}

/// The part of an item that is typed or copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Message)]
pub(crate) enum Part {
    /// The user name, Tab and the password.
    Login,
    User,
    Password,
    Code,
    /// What the item is about when it is no login: a note, card number or public key.
    Content,
}

/// One thing in the vault as the client gives it.
#[derive(Default, DeJson)]
#[nserde(crate = "g1::app::nanoserde", default)]
#[expect(unreachable_pub, reason = "DeJson does not take pub(crate)")]
pub struct Entry {
    pub id: String,
    pub name: Option<String>,
    #[nserde(rename = "type")]
    pub kind: u32,
    pub notes: Option<String>,
    pub login: Option<Login>,
    pub card: Option<Card>,
    #[nserde(rename = "sshKey")]
    pub ssh_key: Option<SshKey>,
}

#[derive(Default, DeJson)]
#[nserde(crate = "g1::app::nanoserde", default)]
#[expect(unreachable_pub, reason = "DeJson does not take pub(crate)")]
pub struct Login {
    pub username: Option<String>,
    pub password: Option<String>,
    pub totp: Option<String>,
    pub uris: Option<Vec<Uri>>,
    #[nserde(rename = "fido2Credentials")]
    pub passkeys: Option<Vec<Passkey>>,
}

#[derive(Default, DeJson)]
#[nserde(crate = "g1::app::nanoserde", default)]
#[expect(unreachable_pub, reason = "DeJson does not take pub(crate)")]
pub struct Uri {
    pub uri: Option<String>,
}

#[derive(Default, DeJson)]
#[nserde(crate = "g1::app::nanoserde", default)]
#[expect(unreachable_pub, reason = "DeJson does not take pub(crate)")]
pub struct Card {
    pub number: Option<String>,
}

#[derive(Default, DeJson)]
#[nserde(crate = "g1::app::nanoserde", default)]
#[expect(unreachable_pub, reason = "DeJson does not take pub(crate)")]
pub struct SshKey {
    #[nserde(rename = "privateKey")]
    pub private: Option<String>,
    #[nserde(rename = "publicKey")]
    pub public: Option<String>,
}

impl Entry {
    pub(crate) fn item(&self) -> Item {
        let login = self.login.as_ref();
        let uris = login.and_then(|l| l.uris.as_ref()).into_iter().flatten();
        let name = self.name.clone().filter(|name| !name.is_empty());
        Item {
            id: self.id.clone(),
            name: name.unwrap_or_else(|| "Without a name".into()),
            user: login.and_then(|l| l.username.clone()).unwrap_or_default(),
            uris: uris.filter_map(|u| u.uri.clone()).collect(),
            kind: match self.kind {
                1 => Kind::Login,
                3 => Kind::Card,
                4 => Kind::Identity,
                5 => Kind::SshKey,
                _ => Kind::Note,
            },
        }
    }

    /// The text of `part`. For [`Part::Code`] that is the secret that codes are made from.
    pub(crate) fn part(&self, part: Part) -> Result<String, String> {
        let filled = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
        let login = |get: fn(&Login) -> &Option<String>| {
            self.login.as_ref().and_then(|login| filled(get(login)))
        };
        let (found, what) = match part {
            Part::User => (login(|l| &l.username), "user name"),
            Part::Password => (login(|l| &l.password), "password"),
            Part::Code => (login(|l| &l.totp), "one-time code"),
            Part::Login => {
                let both = login(|l| &l.password).map(|password| match login(|l| &l.username) {
                    Some(user) => format!("{user}\t{password}"),
                    None => password,
                });
                (both, "password")
            }
            Part::Content => {
                let number = self.card.as_ref().and_then(|card| filled(&card.number));
                let key = self.ssh_key.as_ref().and_then(|key| filled(&key.public));
                (
                    number.or(key).or(filled(&self.notes)),
                    "text, number or key to copy",
                )
            }
        };
        found.ok_or_else(|| format!("This item has no {what}."))
    }

    pub(crate) fn passkeys(&self) -> &[Passkey] {
        let login = self.login.as_ref();
        login
            .and_then(|login| login.passkeys.as_deref())
            .unwrap_or_default()
    }

    pub(crate) fn private_key(&self) -> Option<&str> {
        self.ssh_key.as_ref()?.private.as_deref()
    }
}

/// A login that is about to be saved.
#[derive(Debug, Clone, Default, Message)]
pub(crate) struct NewLogin {
    pub(crate) name: String,
    pub(crate) user: String,
    pub(crate) website: String,
    pub(crate) password: String,
}

#[derive(SerJson)]
#[nserde(crate = "g1::app::nanoserde")]
struct NewEntry {
    #[nserde(rename = "type")]
    kind: u32,
    name: String,
    favorite: bool,
    login: NewEntryLogin,
}

#[derive(SerJson)]
#[nserde(crate = "g1::app::nanoserde")]
struct NewEntryLogin {
    username: String,
    password: String,
    uris: Vec<NewUri>,
}

#[derive(SerJson)]
#[nserde(crate = "g1::app::nanoserde")]
struct NewUri {
    uri: String,
}

impl NewLogin {
    /// A login that has only a passkey.
    fn for_passkey(passkey: &Passkey) -> NewLogin {
        let filled = |text: &Option<String>| text.clone().filter(|text| !text.trim().is_empty());
        NewLogin {
            name: filled(&passkey.site_name).unwrap_or_else(|| passkey.site.clone()),
            user: filled(&passkey.user_name).unwrap_or_default(),
            website: format!("https://{}", passkey.site),
            password: String::new(),
        }
    }

    fn json(&self) -> Result<String, String> {
        if self.name.trim().is_empty() || self.password.is_empty() {
            return Err("Enter a name and a password.".into());
        }
        Ok(self.entry().serialize_json())
    }

    fn entry(&self) -> NewEntry {
        let trimmed = |text: &str| text.trim().to_owned();
        let website = Some(trimmed(&self.website)).filter(|uri| !uri.is_empty());
        NewEntry {
            kind: 1,
            name: trimmed(&self.name),
            favorite: false,
            login: NewEntryLogin {
                username: trimmed(&self.user),
                password: self.password.clone(),
                uris: website.into_iter().map(|uri| NewUri { uri }).collect(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_client_lists() {
        let list = r#"[
            {"passwordHistory":[],"object":"item","id":"1","type":1,"reprompt":0,"name":"GitHub",
             "notes":null,"fields":[],"login":{"uris":[{"uri":"https://github.com"},{"uri":null}],
             "fido2Credentials":[{"credentialId":"00112233-4455-6677-8899-aabbccddeeff",
             "keyType":"public-key","keyAlgorithm":"ECDSA","keyCurve":"P-256","keyValue":"AA",
             "rpId":"github.com","counter":"0","discoverable":"true","userDisplayName":null,
             "creationDate":"2026-01-02T03:04:05.000Z"}],"username":"alex","password":"p@ss \"w\\örd $1","totp":"A",
             "passwordRevisionDate":null},"collectionIds":[]},
            {"id":"2","type":2,"name":"Door code","notes":"4711","secureNote":{"type":0}},
            {"id":"3","type":5,"name":"","notes":null,"sshKey":{"privateKey":"P","publicKey":"K"}},
            {"id":"4","type":3,"name":"Visa","notes":"n","card":{"brand":"Visa","number":"42"}}]"#;
        let entries: Vec<Entry> = read(list).expect("a list");
        let items: Vec<Item> = entries.iter().map(Entry::item).collect();
        assert_eq!((&*items[0].name, &*items[0].user), ("GitHub", "alex"));
        assert_eq!(items[0].uris, ["https://github.com"]);
        assert_eq!(
            items.iter().map(|i| i.kind).collect::<Vec<_>>(),
            [Kind::Login, Kind::Note, Kind::SshKey, Kind::Card]
        );
        assert_eq!(items[2].name, "Without a name");
        assert!(entries[0].passkeys()[0].usable() && entries[1].passkeys().is_empty());

        let part = |n: usize, part: Part| entries[n].part(part).ok();
        assert_eq!(part(0, Part::Password).as_deref(), Some("p@ss \"w\\örd $1"));
        assert_eq!(
            part(0, Part::Login).as_deref(),
            Some("alex\tp@ss \"w\\örd $1")
        );
        assert_eq!(part(1, Part::Content).as_deref(), Some("4711"));
        assert_eq!(part(1, Part::Password), None);
        assert_eq!(part(2, Part::Content).as_deref(), Some("K"));
        assert_eq!(part(3, Part::Content).as_deref(), Some("42"));
        assert_eq!(entries[2].private_key(), Some("P"));
    }

    #[test]
    fn errors_are_said_without_the_noise() {
        let unreachable = "Unable to fetch ServerConfig from https://x/api FetchError: request\n    \
            at ClientRequest.<anonymous> (/snapshot/index.js:1501:11) {\n  code: 'X'\n}\n\
            FetchError: request to https://x/identity failed, reason: \n";
        let Stop::Failed(said) = explain(unreachable) else {
            panic!("no error");
        };
        assert!(said.starts_with("The server can't be reached"), "{said}");
        let wrong = "\nERROR bitwarden_core::client: error=Cryptography error\n\n\
            Cryptography error, The decryption operation failed\n";
        assert_eq!(
            explain(wrong),
            Stop::Failed("The master password is wrong.".into())
        );
        assert_eq!(explain("Code is required.\n"), Stop::Code);
        assert_eq!(explain("You are not logged in."), Stop::LoggedOut);
        assert_eq!(explain("Odd."), Stop::Failed("Odd.".into()));
    }

    #[test]
    fn a_kept_key_is_only_for_the_owner() {
        use std::os::unix::fs::PermissionsExt;
        let home = std::env::temp_dir().join(format!("tess-vault-key-{}", std::process::id()));
        let client = Client::new(&home);
        std::fs::create_dir_all(&client.folder).expect("a folder");
        assert_eq!(client.kept_key(), None);
        for key in ["a longer one", "b"] {
            client.keep_key(key).expect("kept");
            assert_eq!(client.kept_key().as_deref(), Some(key));
        }
        let mode = std::fs::metadata(client.key_file()).expect("the file");
        assert_eq!(mode.permissions().mode() & 0o777, 0o600);
        client.forget_key().expect("forgotten");
        client.forget_key().expect("nothing to forget");
        assert_eq!(client.kept_key(), None);
        std::fs::remove_dir_all(home).expect("remove scratch");
    }

    #[test]
    fn a_new_login_becomes_json() {
        let mut new = NewLogin {
            name: " Forum ".into(),
            user: "me".into(),
            website: String::new(),
            password: "a\"b\\c ".into(),
        };
        let entry: Entry = read(&new.json().expect("json")).expect("an entry");
        assert_eq!(entry.item().name, "Forum");
        assert_eq!(entry.part(Part::Login).as_deref(), Ok("me\ta\"b\\c "));
        new.password.clear();
        assert!(new.json().is_err());
        let passkey = Passkey {
            site: "forum.example".into(),
            user_name: Some("me".into()),
            ..Default::default()
        };
        let json = NewLogin::for_passkey(&passkey).entry().serialize_json();
        let json = passkey::with_passkeys(&json, &vec![passkey.clone()]).expect("json");
        let entry: Entry = read(&json).expect("an entry");
        assert_eq!(entry.item().name, "forum.example");
        assert_eq!(entry.passkeys(), [passkey]);
        for (text, encoded) in [("", ""), ("a", "YQ=="), ("ab", "YWI="), ("abc", "YWJj")] {
            assert_eq!(base64(text.as_bytes()), encoded);
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
    }
}
