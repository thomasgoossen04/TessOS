//! CTAP2, what browsers ask a security key, and the part of CBOR it is written in. This only
//! reads requests and writes answers.

use crate::hid::MESSAGE;

/// Why a request isn't fulfilled, with the numbers of the specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Refusal {
    InvalidCommand = 0x01,
    InvalidCbor = 0x12,
    MissingParameter = 0x14,
    Excluded = 0x19,
    UnsupportedAlgorithm = 0x26,
    Denied = 0x27,
    InvalidOption = 0x2c,
    Cancelled = 0x2d,
    NoCredentials = 0x2e,
    NotAllowed = 0x30,
    PinInvalid = 0x33,
    /// The answer to a browser that only asks which key the owner wants to use.
    PinNotSet = 0x35,
    Other = 0x7f,
}

#[derive(Debug, Clone, PartialEq)]
enum Cbor {
    Int(i64),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<Cbor>),
    Map(Vec<(Cbor, Cbor)>),
    Bool(bool),
    /// Null, or a number with a fraction. Nothing here has a use for them.
    Else,
}

/// Values in values that are read at most.
const DEPTH: u8 = 8;

impl Cbor {
    fn read(bytes: &mut &[u8], depth: u8) -> Option<Cbor> {
        let depth = depth.checked_sub(1)?;
        let (&first, rest) = bytes.split_first()?;
        *bytes = rest;
        let short = first & 0x1f;
        let size = match short {
            0..=23 => 0,
            24..=27 => 1 << (short - 24),
            _ => return None,
        };
        let number = take(bytes, size)?
            .iter()
            .fold(0, |number, byte| number << 8 | u64::from(*byte));
        let number = if size == 0 { u64::from(short) } else { number };
        let length = usize::try_from(number).ok();
        Some(match first >> 5 {
            0 => Cbor::Int(i64::try_from(number).ok()?),
            1 => Cbor::Int(-1 - i64::try_from(number).ok()?),
            2 => Cbor::Bytes(take(bytes, length?)?.to_vec()),
            3 => Cbor::Text(String::from_utf8(take(bytes, length?)?.to_vec()).ok()?),
            // Each value takes a byte at least, so nothing here is larger than the message.
            4 => Cbor::Array(
                (0..number)
                    .map(|_| Cbor::read(bytes, depth))
                    .collect::<Option<_>>()?,
            ),
            5 => Cbor::Map(
                (0..number)
                    .map(|_| Some((Cbor::read(bytes, depth)?, Cbor::read(bytes, depth)?)))
                    .collect::<Option<_>>()?,
            ),
            7 if short == 20 || short == 21 => Cbor::Bool(short == 21),
            7 => Cbor::Else,
            _ => return None,
        })
    }

    fn write(&self, to: &mut Vec<u8>) {
        let mut head = |kind: u8, number: u64| {
            let bytes = number.to_be_bytes();
            let (short, size) = match number {
                0..=23 => (number as u8, 0),
                24..=0xff => (24, 1),
                0x100..=0xffff => (25, 2),
                0x1_0000..=0xffff_ffff => (26, 4),
                _ => (27, 8),
            };
            to.push(kind << 5 | short);
            to.extend(&bytes[8 - size..]);
        };
        match self {
            Cbor::Int(number) if *number < 0 => head(1, (-1 - number).unsigned_abs()),
            Cbor::Int(number) => head(0, number.unsigned_abs()),
            Cbor::Bytes(bytes) => {
                head(2, bytes.len() as u64);
                to.extend(bytes);
            }
            Cbor::Text(text) => {
                head(3, text.len() as u64);
                to.extend(text.as_bytes());
            }
            Cbor::Array(values) => {
                head(4, values.len() as u64);
                values.iter().for_each(|value| value.write(to));
            }
            Cbor::Map(pairs) => {
                head(5, pairs.len() as u64);
                for (key, value) in pairs {
                    key.write(to);
                    value.write(to);
                }
            }
            Cbor::Bool(on) => head(7, 20 + u64::from(*on)),
            Cbor::Else => head(7, 22),
        }
    }

    fn get(&self, key: &Cbor) -> Option<&Cbor> {
        let Cbor::Map(pairs) = self else {
            return None;
        };
        pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn at(&self, key: i64) -> Option<&Cbor> {
        self.get(&Cbor::Int(key))
    }

    fn named(&self, key: &str) -> Option<&Cbor> {
        self.get(&text(key))
    }

    fn bytes(&self) -> Option<Vec<u8>> {
        match self {
            Cbor::Bytes(bytes) => Some(bytes.clone()),
            _ => None,
        }
    }

    fn text(&self) -> Option<String> {
        match self {
            Cbor::Text(text) => Some(text.clone()),
            _ => None,
        }
    }

    fn items(&self) -> &[Cbor] {
        match self {
            Cbor::Array(items) => items,
            _ => &[],
        }
    }
}

fn take<'a>(bytes: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
    let (taken, rest) = bytes.split_at_checked(length)?;
    *bytes = rest;
    Some(taken)
}

fn text(text: &str) -> Cbor {
    Cbor::Text(text.into())
}

/// A map with its keys in the order they are given, which has to be the one of the specification:
/// shorter ones first.
fn map<const N: usize>(pairs: [(Cbor, Cbor); N]) -> Cbor {
    Cbor::Map(pairs.into())
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Request {
    Info,
    Create(Create),
    Assert(Assert),
    /// Which key does the owner want to use?
    Touch,
}

/// A website wants a new passkey.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Create {
    pub(crate) client: Vec<u8>,
    pub(crate) site: String,
    pub(crate) site_name: Option<String>,
    pub(crate) user: Vec<u8>,
    pub(crate) user_name: Option<String>,
    pub(crate) user_display: Option<String>,
    /// The passkeys the account has. A key makes no second one next to its own.
    pub(crate) exclude: Vec<Vec<u8>>,
    pub(crate) discoverable: bool,
}

/// A website wants a signature by a passkey.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Assert {
    pub(crate) client: Vec<u8>,
    pub(crate) site: String,
    /// The passkeys that will do, or any of the site's if empty.
    pub(crate) allow: Vec<Vec<u8>>,
    /// The browser only looks whether the key has one of them, without the owner.
    pub(crate) silent: bool,
}

fn ids(list: Option<&Cbor>) -> Vec<Vec<u8>> {
    let items = list.map(Cbor::items).unwrap_or_default();
    items
        .iter()
        .filter_map(|item| item.named("id")?.bytes())
        .collect()
}

impl Request {
    pub(crate) fn read(message: &[u8]) -> Result<Request, Refusal> {
        let (command, mut rest) = message.split_first().ok_or(Refusal::InvalidCommand)?;
        let mut body = || Cbor::read(&mut rest, DEPTH).ok_or(Refusal::InvalidCbor);
        match command {
            0x01 => Request::create(&body()?),
            0x02 => Request::assert(&body()?),
            0x04 => Ok(Request::Info),
            // Resetting the key would delete passkeys, and there is never a next assertion.
            0x07 | 0x08 => Err(Refusal::NotAllowed),
            _ => Err(Refusal::InvalidCommand),
        }
    }

    fn create(body: &Cbor) -> Result<Request, Refusal> {
        match body.at(8).map(Cbor::bytes) {
            Some(Some(pin)) if pin.is_empty() => return Ok(Request::Touch),
            Some(_) => return Err(Refusal::PinInvalid),
            None => {}
        }
        let missing = Refusal::MissingParameter;
        let site = body.at(2).ok_or(missing)?;
        let user = body.at(3).ok_or(missing)?;
        let kinds = body.at(4).ok_or(missing)?.items();
        let es256 = Some(&Cbor::Int(ES256));
        if !kinds.iter().any(|kind| kind.named("alg") == es256) {
            return Err(Refusal::UnsupportedAlgorithm);
        }
        let option = |name| body.at(7).and_then(|options| options.named(name));
        if option("up") == Some(&Cbor::Bool(false)) {
            return Err(Refusal::InvalidOption);
        }
        Ok(Request::Create(Create {
            client: client(body.at(1))?,
            site: site.named("id").and_then(Cbor::text).ok_or(missing)?,
            site_name: site.named("name").and_then(Cbor::text),
            user: user.named("id").and_then(Cbor::bytes).ok_or(missing)?,
            user_name: user.named("name").and_then(Cbor::text),
            user_display: user.named("displayName").and_then(Cbor::text),
            exclude: ids(body.at(5)),
            discoverable: option("rk") == Some(&Cbor::Bool(true)),
        }))
    }

    fn assert(body: &Cbor) -> Result<Request, Refusal> {
        match body.at(6).map(Cbor::bytes) {
            Some(Some(pin)) if pin.is_empty() => return Ok(Request::Touch),
            Some(_) => return Err(Refusal::PinInvalid),
            None => {}
        }
        let up = body.at(5).and_then(|options| options.named("up"));
        Ok(Request::Assert(Assert {
            client: client(body.at(2))?,
            site: body
                .at(1)
                .and_then(Cbor::text)
                .ok_or(Refusal::MissingParameter)?,
            allow: ids(body.at(3)),
            silent: up == Some(&Cbor::Bool(false)),
        }))
    }
}

/// The hash of what the browser says about the request.
fn client(value: Option<&Cbor>) -> Result<Vec<u8>, Refusal> {
    let hash = value
        .and_then(Cbor::bytes)
        .ok_or(Refusal::MissingParameter)?;
    // What is signed after it could be shifted otherwise.
    if hash.len() == 32 {
        Ok(hash)
    } else {
        Err(Refusal::InvalidCbor)
    }
}

/// ECDSA on P-256 with SHA-256, the algorithm of Bitwarden's passkeys.
const ES256: i64 = -7;
/// The model of the key, which is all zeros for one that doesn't say.
const MODEL: [u8; 16] = [0; 16];

/// The passkeys a browser may ask for in one request, and the longest name of one. They fit in a
/// message together.
const LIST: i64 = 32;
const NAME: i64 = 128;

/// What the key can do. `uv` is that it checks by itself who is there, so browsers ask for no PIN.
pub(crate) fn info() -> Vec<u8> {
    done(&map([
        (Cbor::Int(1), Cbor::Array(vec![text("FIDO_2_0")])),
        (Cbor::Int(3), Cbor::Bytes(MODEL.into())),
        (
            Cbor::Int(4),
            map([
                (text("rk"), Cbor::Bool(true)),
                (text("up"), Cbor::Bool(true)),
                (text("uv"), Cbor::Bool(true)),
                (text("plat"), Cbor::Bool(false)),
            ]),
        ),
        (Cbor::Int(5), Cbor::Int(MESSAGE as i64)),
        (Cbor::Int(7), Cbor::Int(LIST)),
        (Cbor::Int(8), Cbor::Int(NAME)),
    ]))
}

fn done(body: &Cbor) -> Vec<u8> {
    let mut message = vec![0];
    body.write(&mut message);
    message
}

/// What the key vouches for: the site, how the owner was there, and how often it has signed. That
/// the passkey is in a vault which is on other devices as well is part of it.
pub(crate) fn data(site_hash: &[u8], owner: bool, count: u32) -> Vec<u8> {
    const PRESENT_AND_VERIFIED: u8 = 0x01 | 0x04;
    const BACKED_UP: u8 = 0x08 | 0x10;
    let mut data = site_hash.to_vec();
    data.push(if owner { PRESENT_AND_VERIFIED } else { 0 } | BACKED_UP);
    data.extend(count.to_be_bytes());
    data
}

/// The answer to [`Create`]. `point` is the public key as X9.62 writes it: 4, x and y.
pub(crate) fn created(site_hash: &[u8], id: &[u8], point: &[u8; 65]) -> Vec<u8> {
    const HAS_KEY: u8 = 0x40;
    let mut data = data(site_hash, true, 0);
    data[32] |= HAS_KEY;
    data.extend(MODEL);
    data.extend((id.len() as u16).to_be_bytes());
    data.extend(id);
    map([
        (Cbor::Int(1), Cbor::Int(2)),
        (Cbor::Int(3), Cbor::Int(ES256)),
        (Cbor::Int(-1), Cbor::Int(1)),
        (Cbor::Int(-2), Cbor::Bytes(point[1..33].into())),
        (Cbor::Int(-3), Cbor::Bytes(point[33..].into())),
    ])
    .write(&mut data);
    done(&map([
        (Cbor::Int(1), text("none")),
        (Cbor::Int(2), Cbor::Bytes(data)),
        (Cbor::Int(3), map([])),
    ]))
}

/// The account of a passkey, for the website and the browser.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct User {
    pub(crate) id: Vec<u8>,
    pub(crate) name: Option<String>,
    pub(crate) display: Option<String>,
}

/// The answer to [`Assert`].
pub(crate) fn asserted(
    id: &[u8],
    data: Vec<u8>,
    signature: Vec<u8>,
    user: Option<User>,
) -> Vec<u8> {
    let mut answer = Vec::from([
        (
            Cbor::Int(1),
            map([
                (text("id"), Cbor::Bytes(id.into())),
                (text("type"), text("public-key")),
            ]),
        ),
        (Cbor::Int(2), Cbor::Bytes(data)),
        (Cbor::Int(3), Cbor::Bytes(signature)),
    ]);
    if let Some(user) = user {
        let mut about = vec![(text("id"), Cbor::Bytes(user.id))];
        about.extend(user.name.map(|name| (text("name"), Cbor::Text(name))));
        let display = user.display;
        about.extend(display.map(|name| (text("displayName"), Cbor::Text(name))));
        answer.push((Cbor::Int(4), Cbor::Map(about)));
    }
    done(&Cbor::Map(answer))
}
