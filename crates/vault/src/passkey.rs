//! Passkeys of the vault: what a website asks the virtual security key is answered here. OpenSSL
//! makes the keys and signs, and gets private keys through pipes only.

use std::path::Path;
use std::process::{Command, Stdio};

use g1::app::{DeJson, SerJson, nanoserde};

use crate::conf;
use crate::ctap::{self, Assert, Create, Refusal, Request, User};
use crate::hid::Progress;

/// A passkey as Bitwarden's client reads and writes it, with every value as text.
#[derive(Debug, Clone, Default, PartialEq, DeJson, SerJson)]
#[nserde(crate = "g1::app::nanoserde", default)]
#[expect(unreachable_pub, reason = "DeJson does not take pub(crate)")]
pub struct Passkey {
    #[nserde(rename = "credentialId")]
    pub id: String,
    #[nserde(rename = "keyType")]
    pub kind: String,
    #[nserde(rename = "keyAlgorithm")]
    pub algorithm: String,
    #[nserde(rename = "keyCurve")]
    pub curve: String,
    /// PKCS #8 in base64.
    #[nserde(rename = "keyValue")]
    pub key: String,
    #[nserde(rename = "rpId")]
    pub site: String,
    #[nserde(rename = "rpName")]
    pub site_name: Option<String>,
    #[nserde(rename = "userHandle")]
    pub user: Option<String>,
    #[nserde(rename = "userName")]
    pub user_name: Option<String>,
    #[nserde(rename = "userDisplayName")]
    pub user_display: Option<String>,
    pub counter: String,
    pub discoverable: String,
    #[nserde(rename = "creationDate")]
    pub created: Option<String>,
}

impl Passkey {
    /// The name websites know it by. Bitwarden writes most as a UUID.
    fn raw_id(&self) -> Option<Vec<u8>> {
        if let Some(id) = self.id.strip_prefix("b64.") {
            return from_base64(id);
        }
        let hex: String = self.id.chars().filter(|c| *c != '-').collect();
        if hex.len() != 32 || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let byte = |at| u8::from_str_radix(&hex[at..at + 2], 16).ok();
        (0..32).step_by(2).map(byte).collect()
    }

    pub(crate) fn usable(&self) -> bool {
        self.curve == "P-256" && self.raw_id().is_some()
    }

    /// How often it has signed. Bitwarden leaves this at 0, which means that it doesn't count.
    pub(crate) fn count(&self) -> u32 {
        self.counter.parse().unwrap_or_default()
    }

    fn account(&self) -> String {
        let names = [&self.user_name, &self.user_display];
        let name = names.into_iter().flatten().find(|name| !name.is_empty());
        name.cloned().unwrap_or_default()
    }
}

/// What the owner is asked in a window.
#[derive(Debug, Clone, Default, PartialEq, DeJson, SerJson)]
#[nserde(crate = "g1::app::nanoserde", default)]
#[expect(unreachable_pub, reason = "DeJson does not take pub(crate)")]
pub struct Question {
    pub about: About,
    pub site: String,
    /// The account on the website.
    pub user: String,
    pub choices: Vec<Choice>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, DeJson, SerJson)]
#[expect(unreachable_pub, reason = "DeJson does not take pub(crate)")]
pub enum About {
    /// Which passkey to sign in with.
    #[default]
    Use,
    /// Which login gets the new passkey.
    Save,
    /// The account has a passkey here already.
    Exists,
    /// Whether to use this key and not another one.
    Touch,
}

#[derive(Debug, Clone, Default, PartialEq, DeJson, SerJson)]
#[nserde(crate = "g1::app::nanoserde", default)]
#[expect(unreachable_pub, reason = "DeJson does not take pub(crate)")]
pub struct Choice {
    pub name: String,
    pub user: String,
}

/// A login that can get a passkey.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Login {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) user: String,
}

/// The open vault, and its owner.
pub(crate) trait Desk {
    /// The passkeys of `site` with the names of their logins.
    fn passkeys(&self, site: &str) -> Vec<(String, Passkey)>;
    /// The logins of `site` without a passkey.
    fn logins(&self, site: &str) -> Vec<Login>;
    /// Which of the choices the owner takes, which is 0 for a question without any.
    fn choose(&self, question: Question, progress: &Progress) -> Result<usize, Refusal>;
    /// Adds the passkey to a login, or to a new one.
    fn save(&self, passkey: &Passkey, login: Option<&str>) -> Result<(), String>;
    /// Counts one more signature and returns how many there are.
    fn count(&self, passkey: &Passkey) -> Result<u32, String>;
    /// A folder that only the owner can enter.
    fn folder(&self) -> Result<std::path::PathBuf, String>;
    /// Tells the owner why it didn't work.
    fn failed(&self, error: &str);
}

/// Answers a message of a browser.
pub(crate) fn answer(desk: &impl Desk, message: &[u8], progress: &Progress) -> Vec<u8> {
    let answer = Request::read(message).and_then(|request| match request {
        Request::Info => Ok(ctap::info()),
        Request::Create(create) => save(desk, &create, progress),
        Request::Assert(assert) => sign_in(desk, &assert, progress),
        Request::Touch => {
            let question = Question {
                about: About::Touch,
                ..Default::default()
            };
            desk.choose(question, progress)?;
            Err(Refusal::PinNotSet)
        }
    });
    answer.unwrap_or_else(|refusal| vec![refusal as u8])
}

fn save(desk: &impl Desk, create: &Create, progress: &Progress) -> Result<Vec<u8>, Refusal> {
    let named = |name: &Option<String>| name.clone().filter(|name| !name.is_empty());
    let user = named(&create.user_name).or(named(&create.user_display));
    let user = user.unwrap_or_default();
    let mut question = Question {
        about: About::Exists,
        site: create.site.clone(),
        user: user.clone(),
        choices: Vec::new(),
    };
    let there = desk.passkeys(&create.site);
    let mut ids = there.iter().filter_map(|(_, passkey)| passkey.raw_id());
    if ids.any(|id| create.exclude.contains(&id)) {
        // The website learns this only after the owner has seen it.
        desk.choose(question, progress)?;
        return Err(Refusal::Excluded);
    }
    let mut logins = desk.logins(&create.site);
    logins.sort_by_key(|login| login.user != user);
    let new = Choice {
        name: "New login".into(),
        user: String::new(),
    };
    let known = logins.iter().map(|login| Choice {
        name: login.name.clone(),
        user: login.user.clone(),
    });
    question.about = About::Save;
    // The login of the same account is the likely one.
    let fits = logins.first().is_some_and(|login| login.user == user);
    question.choices = if fits {
        known.chain([new]).collect()
    } else {
        [new].into_iter().chain(known).collect()
    };
    let chosen = desk.choose(question, progress)?;
    let login = if fits {
        logins.get(chosen)
    } else {
        chosen.checked_sub(1).and_then(|chosen| logins.get(chosen))
    };
    let made = || -> Result<Vec<u8>, String> {
        let key = openssl(
            &[
                "genpkey",
                "-algorithm",
                "EC",
                "-pkeyopt",
                "ec_paramgen_curve:P-256",
                "-outform",
                "DER",
            ],
            &[],
        )?;
        let public = openssl(
            &["pkey", "-inform", "DER", "-pubout", "-outform", "DER"],
            &key,
        )?;
        let point: &[u8; 65] = public.last_chunk().ok_or("OpenSSL gave no public key")?;
        let passkey = Passkey {
            id: read("/proc/sys/kernel/random/uuid")?,
            kind: "public-key".into(),
            algorithm: "ECDSA".into(),
            curve: "P-256".into(),
            key: to_base64(&key),
            site: create.site.clone(),
            site_name: create.site_name.clone(),
            user: Some(to_base64(&create.user)),
            user_name: create.user_name.clone(),
            user_display: create.user_display.clone(),
            counter: "0".into(),
            discoverable: create.discoverable.to_string(),
            created: Some(now()?),
        };
        let id = passkey.raw_id().ok_or("the kernel gave no UUID")?;
        let answer = ctap::created(&hash(&create.site)?, &id, point);
        // The website must not get a passkey that isn't in the vault.
        desk.save(&passkey, login.map(|login| login.id.as_str()))?;
        Ok(answer)
    };
    made().map_err(|error| {
        desk.failed(&error);
        Refusal::Other
    })
}

fn sign_in(desk: &impl Desk, assert: &Assert, progress: &Progress) -> Result<Vec<u8>, Refusal> {
    let mut fits = desk.passkeys(&assert.site);
    fits.retain(|(_, passkey)| match passkey.raw_id() {
        Some(_) if assert.allow.is_empty() => passkey.discoverable == "true" && !assert.silent,
        Some(id) => assert.allow.contains(&id),
        None => false,
    });
    if fits.is_empty() {
        return Err(Refusal::NoCredentials);
    }
    let mut chosen = 0;
    if !assert.silent {
        let choices = fits.iter().map(|(name, passkey)| Choice {
            name: name.clone(),
            user: passkey.account(),
        });
        let question = Question {
            about: About::Use,
            site: assert.site.clone(),
            user: String::new(),
            choices: choices.collect(),
        };
        chosen = desk.choose(question, progress)?;
    }
    let (_, passkey) = fits.get(chosen).ok_or(Refusal::Denied)?;
    let signed = || -> Result<Vec<u8>, String> {
        let count = match passkey.count() {
            0 => 0,
            count if assert.silent => count,
            _ => desk.count(passkey)?,
        };
        let id = passkey.raw_id().unwrap_or_default();
        let data = ctap::data(&hash(&assert.site)?, !assert.silent, count);
        let key = from_base64(&passkey.key).ok_or("the passkey can't be read")?;
        let signature = sign(&desk.folder()?, &key, &[&data[..], &assert.client].concat())?;
        let user = passkey.user.as_deref().and_then(from_base64);
        let user = user.filter(|_| !assert.silent).map(|id| User {
            id,
            name: passkey.user_name.clone(),
            display: passkey.user_display.clone(),
        });
        Ok(ctap::asserted(&id, data, signature, user))
    };
    signed().map_err(|error| {
        desk.failed(&error);
        Refusal::Other
    })
}

/// Whether a login with this address is one of `site`, or the other way around.
pub(crate) fn belongs(uri: &str, site: &str) -> bool {
    let host = conf::host(uri).split(':').next().unwrap_or_default();
    let host = host.to_lowercase();
    let below = |one: &str, other: &str| {
        one.strip_suffix(other)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    };
    host.contains('.') && (below(&host, site) || below(site, &host)) || host == site
}

fn openssl(args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Write;
    let failed = |e: std::io::Error| format!("can't run openssl: {e}");
    let mut child = Command::new("openssl")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    if let Some(mut stdin) = child.stdin.take() {
        // One that stopped without reading fails below.
        drop(stdin.write_all(input));
    }
    let output = child.wait_with_output().map_err(failed)?;
    if output.status.success() && !output.stdout.is_empty() {
        Ok(output.stdout)
    } else {
        Err("OpenSSL failed.".into())
    }
}

fn hash(site: &str) -> Result<Vec<u8>, String> {
    openssl(&["dgst", "-sha256", "-binary"], site.as_bytes())
}

/// Signs `data`, which is no secret and goes through a file, as the key takes the pipe.
fn sign(folder: &Path, key: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    let file = folder.join("to-sign");
    std::fs::write(&file, data).map_err(|e| format!("can't write {}: {e}", file.display()))?;
    let args = "pkeyutl -sign -rawin -digest sha256 -keyform DER -inkey /dev/stdin -in";
    let mut args: Vec<&str> = args.split(' ').collect();
    let path = file.to_string_lossy();
    args.push(&path);
    let signature = openssl(&args, key);
    drop(std::fs::remove_file(&file));
    signature
}

fn read(path: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("can't read {path}: {e}"))?;
    Ok(text.trim().into())
}

/// The time as JavaScript writes it.
fn now() -> Result<String, String> {
    let output = Command::new("date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%S.000Z"])
        .output()
        .map_err(|e| format!("can't run date: {e}"))?;
    Ok(String::from_utf8_lossy(&output.stdout).trim().into())
}

/// Base64 as Bitwarden writes it in passkeys: for addresses, and without padding.
fn to_base64(bytes: &[u8]) -> String {
    let text = crate::bw::base64(bytes);
    text.trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let (mut bits, mut count) = (0_u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        let digit = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(digit);
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    Some(bytes)
}

/// `item`, the JSON of a login, with `passkeys` for the ones it has. The rest stays as it is, also
/// what this program doesn't know.
pub(crate) fn with_passkeys(item: &str, passkeys: &Vec<Passkey>) -> Option<String> {
    let login = member(item, "login")?;
    let inside = &item[login.clone()];
    let list = passkeys.serialize_json();
    let (range, text) = match member(inside, "fido2Credentials") {
        Some(range) => (range, list),
        None => {
            let empty = inside.strip_prefix('{')?.trim_start().starts_with('}');
            let comma = if empty { "" } else { "," };
            (1..1, format!("\"fido2Credentials\":{list}{comma}"))
        }
    };
    let (start, end) = (login.start + range.start, login.start + range.end);
    Some(format!("{}{text}{}", &item[..start], &item[end..]))
}

/// Where the value of `key` is in `object`, which is valid JSON.
fn member(object: &str, key: &str) -> Option<std::ops::Range<usize>> {
    let bytes = object.as_bytes();
    let string_end = |start: usize| {
        let mut at = start + 1;
        while *bytes.get(at)? != b'"' {
            at += if bytes[at] == b'\\' { 2 } else { 1 };
        }
        Some(at + 1)
    };
    let (mut at, mut depth) = (0, 0);
    // The key before the value that is being read, and where the value starts.
    let (mut name, mut value) = (None, None);
    let mut last = 0..0;
    while at < bytes.len() {
        let mut next = at + 1;
        match bytes[at] {
            b'"' => {
                next = string_end(at)?;
                last = at + 1..next - 1;
            }
            b'{' | b'[' => depth += 1,
            b':' if depth == 1 => {
                name = Some(&object[last.clone()]);
                value = Some(next);
            }
            c @ (b',' | b'}' | b']') => {
                if depth == 1
                    && let Some(start) = value.take()
                    && name == Some(key)
                {
                    return Some(start..at);
                }
                if c != b',' {
                    depth -= 1;
                }
            }
            _ => {}
        }
        at = next;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid::tests::Browser;
    use std::os::unix::net::UnixStream;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    /// A vault in memory whose owner takes the last choice.
    #[derive(Default)]
    struct Sample {
        saved: Mutex<Vec<(Option<String>, Passkey)>>,
        asked: Mutex<Vec<Question>>,
        refuses: bool,
        folder: PathBuf,
    }

    impl Desk for Arc<Sample> {
        fn passkeys(&self, site: &str) -> Vec<(String, Passkey)> {
            let saved = self.saved.lock().expect("saved");
            let fits = saved.iter().filter(|(_, passkey)| passkey.site == site);
            fits.map(|(_, p)| ("Forum".into(), p.clone())).collect()
        }

        fn logins(&self, _site: &str) -> Vec<Login> {
            let login = |id: &str, user: &str| Login {
                id: id.into(),
                name: "Forum".into(),
                user: user.into(),
            };
            vec![login("1", "sam"), login("2", "alex")]
        }

        fn choose(&self, question: Question, _progress: &Progress) -> Result<usize, Refusal> {
            let last = question.choices.len().saturating_sub(1);
            self.asked.lock().expect("asked").push(question);
            if self.refuses {
                Err(Refusal::Denied)
            } else {
                Ok(last)
            }
        }

        fn save(&self, passkey: &Passkey, login: Option<&str>) -> Result<(), String> {
            let saved = (login.map(Into::into), passkey.clone());
            self.saved.lock().expect("saved").push(saved);
            Ok(())
        }

        fn count(&self, passkey: &Passkey) -> Result<u32, String> {
            Ok(passkey.count() + 1)
        }

        fn folder(&self) -> Result<PathBuf, String> {
            Ok(self.folder.clone())
        }

        fn failed(&self, error: &str) {
            panic!("{error}");
        }
    }

    fn sample(name: &str) -> Arc<Sample> {
        let folder = format!("tess-vault-passkey-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(folder);
        std::fs::create_dir_all(&folder).expect("a folder");
        Arc::new(Sample {
            folder,
            ..Default::default()
        })
    }

    fn browser(desk: &Arc<Sample>) -> Browser {
        let (ours, theirs) = UnixStream::pair().expect("a pair");
        let desk = Arc::clone(desk);
        std::thread::spawn(move || {
            crate::hid::serve(ours, move |message, progress| {
                answer(&desk, message, progress)
            })
        });
        Browser::new(theirs)
    }

    fn text(text: &str) -> Vec<u8> {
        assert!(text.len() < 24);
        [&[0x60 | text.len() as u8], text.as_bytes()].concat()
    }

    /// `{1: hash, 2: {id}, 3: {id, name}, 4: [{alg, type}], 5: [{id}], 7: {rk}}`, as browsers
    /// write it.
    fn create(alg: u8, exclude: &[u8]) -> Vec<u8> {
        let mut message = vec![0x01, 0xa6, 0x01, 0x58, 32];
        message.extend([9; 32]);
        message.extend([&[0x02, 0xa1][..], &text("id"), &text("forum.example")].concat());
        message.extend([&[0x03, 0xa2][..], &text("id"), &[0x42, 1, 2]].concat());
        message.extend([text("name"), text("alex")].concat());
        message.extend([&[0x04, 0x81, 0xa2][..], &text("alg"), &[alg]].concat());
        message.extend([text("type"), text("public-key")].concat());
        message.extend([&[0x05, 0x81, 0xa1][..], &text("id")].concat());
        message.extend([&[0x40 | exclude.len() as u8], exclude].concat());
        message.extend([&[0x07, 0xa1][..], &text("rk"), &[0xf5]].concat());
        message
    }

    /// `{1: site, 2: hash, 5: {up}}`, with `3: [{id}]` if there is an `id`.
    fn assert(site: &str, id: Option<&[u8]>, up: bool) -> Vec<u8> {
        let mut message = vec![0x02, 0xa3 + u8::from(id.is_some()), 0x01];
        message.extend(text(site));
        message.extend([&[0x02, 0x58, 32][..], &[9; 32]].concat());
        if let Some(id) = id {
            message.extend([&[0x03, 0x81, 0xa1][..], &text("id")].concat());
            message.extend([&[0x40 | id.len() as u8], id].concat());
        }
        message.extend([&[0x05, 0xa1][..], &text("up"), &[0xf4 + u8::from(up)]].concat());
        message
    }

    /// Checks the signature in an answer to [`assert`] with the public key of the passkey.
    fn verified(folder: &Path, passkey: &Passkey, answer: &[u8]) -> bool {
        // 0, {1: {id: 16 bytes, type}, 2: 37 bytes, 3: signature
        let data = 3 + 1 + 3 + 17 + 5 + 11 + 1 + 2;
        let signature = &answer[data + 37 + 1..];
        assert_eq!((answer[data - 1], signature[0]), (37, 0x58));
        let signature = &signature[2..][..usize::from(signature[1])];
        let write = |name: &str, bytes: &[u8]| {
            std::fs::write(folder.join(name), bytes).expect("written");
            folder.join(name).to_string_lossy().into_owned()
        };
        let signed = write("signed", &[&answer[data..][..37], &[9; 32]].concat());
        let signature = write("signature", signature);
        let key = from_base64(&passkey.key).expect("a key");
        let args = ["pkey", "-inform", "DER", "-pubout"];
        let public = write("public", &openssl(&args, &key).expect("public"));
        let args = [
            "dgst",
            "-sha256",
            "-verify",
            &public,
            "-signature",
            &signature,
            &signed,
        ];
        openssl(&args, &[]).is_ok()
    }

    #[test]
    fn a_saved_passkey_signs_in() {
        let desk = sample("signs");
        let mut browser = browser(&desk);
        assert_eq!(browser.ask(&[4])[..2], [0, 0xa6]);
        assert_eq!(browser.ask(&assert("forum.example", None, true)), [0x2e]);

        let created = browser.ask(&create(0x26, &[1]));
        assert_eq!(created[0], 0);
        let (login, passkey) = desk.saved.lock().expect("saved")[0].clone();
        // The login of the account comes first and the new one last, which the owner took.
        assert_eq!(login, None);
        let asked = desk.asked.lock().expect("asked").pop().expect("a question");
        assert_eq!((asked.about, &*asked.site), (About::Save, "forum.example"));
        let names: Vec<_> = asked.choices.iter().map(|c| (&*c.name, &*c.user)).collect();
        assert_eq!(
            names,
            [("Forum", "alex"), ("Forum", "sam"), ("New login", "")]
        );
        assert_eq!(passkey.user.as_deref(), Some("AQI"));
        assert_eq!(passkey.discoverable, "true");
        let id = passkey.raw_id().expect("an id");
        assert!(created.windows(16).any(|part| part == id));
        // The flags after the hash of the site: present, verified, in a vault, and with a key.
        let hash = hash("forum.example").expect("a hash");
        let at = created.windows(32).position(|part| part == hash);
        assert_eq!(created[at.expect("the hash") + 32], 0x5d);

        for (id, up) in [(None, true), (Some(&id[..]), true), (Some(&id[..]), false)] {
            let answer = browser.ask(&assert("forum.example", id, up));
            assert_eq!(answer[0], 0, "{answer:?}");
            assert!(verified(&desk.folder, &passkey, &answer));
            assert_eq!(desk.asked.lock().expect("asked").pop().is_some(), up);
        }
        assert_eq!(browser.ask(&assert("other.example", None, true)), [0x2e]);
        assert_eq!(
            browser.ask(&assert("forum.example", Some(&[1; 16]), true)),
            [0x2e]
        );
        assert_eq!(browser.ask(&create(0x26, &id)), [0x19]);
        assert_eq!(desk.saved.lock().expect("saved").len(), 1);
        assert!(!desk.folder.join("to-sign").exists());
        std::fs::remove_dir_all(&desk.folder).expect("remove scratch");
    }

    #[test]
    fn nothing_happens_without_the_owner() {
        let mut desk = sample("refuses");
        Arc::get_mut(&mut desk).expect("the only one").refuses = true;
        let mut browser = browser(&desk);
        assert_eq!(browser.ask(&create(0x26, &[1])), [0x27]);
        assert_eq!(browser.ask(&create(0x27, &[1])), [0x26]);
        assert!(desk.saved.lock().expect("saved").is_empty());
        for (message, refusal) in [
            (&[9][..], 0x01),
            (&[7], 0x30),
            (&[1], 0x12),
            (&[1, 0xa0], 0x14),
            (&[2, 0x9b, 255, 255, 255, 255, 255, 255, 255, 255], 0x12),
            (&[2; 40], 0x14),
            (
                &[1, 0x81, 0x81, 0x81, 0x81, 0x81, 0x81, 0x81, 0x81, 1],
                0x12,
            ),
            // A browser that asks which key to use.
            (&[1, 0xa1, 8, 0x40], 0x27),
            (&[1, 0xa1, 8, 0x41, 0], 0x33),
        ] {
            assert_eq!(browser.ask(message), [refusal], "{message:?}");
        }
        std::fs::remove_dir_all(&desk.folder).expect("remove scratch");
    }

    #[test]
    fn only_the_passkeys_of_a_login_change() {
        let passkeys = vec![Passkey {
            id: "x".into(),
            ..Default::default()
        }];
        let list = passkeys.serialize_json();
        for (login, changed) in [
            (
                r#"{"a":[1,{"fido2Credentials":2}],"fido2Credentials":[{"k":"]}"}],"b":"é"}"#,
                format!(
                    r#"{{"a":[1,{{"fido2Credentials":2}}],"fido2Credentials":{list},"b":"é"}}"#
                ),
            ),
            (
                r#"{"password":"\",\"login\":{"}"#,
                format!(r#"{{"fido2Credentials":{list},"password":"\",\"login\":{{"}}"#),
            ),
            ("{}", format!(r#"{{"fido2Credentials":{list}}}"#)),
        ] {
            let item = |login: &str| format!(r#"{{"notes":"\\","login":{login},"new":null}}"#);
            assert_eq!(with_passkeys(&item(login), &passkeys), Some(item(&changed)));
        }
        assert_eq!(with_passkeys(r#"{"login":null}"#, &passkeys), None);
        assert_eq!(with_passkeys(r#"{"notes":"login"}"#, &passkeys), None);
    }

    #[test]
    fn ids_and_addresses_are_read_as_bitwarden_writes_them() {
        let id = |id: &str| {
            let passkey = Passkey {
                id: id.into(),
                ..Default::default()
            };
            passkey.raw_id()
        };
        let uuid = id("00112233-4455-6677-8899-aabbccddeeff").expect("an id");
        assert_eq!((uuid.len(), uuid[1], uuid[15]), (16, 0x11, 0xff));
        assert_eq!(id("b64.-_8"), Some(vec![0xfb, 0xff]));
        assert_eq!(id("é0112233-4455-6677-8899-aabbccddeef"), None);
        assert_eq!(id(""), None);
        for bytes in [&[][..], &[1], &[1, 2], &[250, 251, 252, 253]] {
            assert_eq!(from_base64(&to_base64(bytes)).as_deref(), Some(bytes));
        }
        assert!(belongs("https://www.forum.example/login", "forum.example"));
        assert!(belongs("https://forum.example:8443", "login.forum.example"));
        assert!(belongs("http://localhost:3000", "localhost"));
        assert!(!belongs("https://badforum.example", "forum.example"));
        assert!(!belongs("https://example", "forum.example"));
        assert!(!belongs("", "forum.example"));
    }
}
