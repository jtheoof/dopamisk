//! EVE's login server: OAuth 2 with PKCE, as in
//! <https://developers.eveonline.com/docs/services/sso/>. There's no client
//! secret: Dopamisk's code is public, so it couldn't be one.

use super::callback::REDIRECT;
use super::{Problem, Token};
use crate::eve_api;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use base64::Engine as _;
use ring::rand::SecureRandom as _;
use ring::{digest, signature};
use serde::Deserialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Not asked where the rest is: a fixed address can't be changed on the way.
const LOGIN: &str = "https://login.eveonline.com";
/// Who signs the tokens: it has been both.
const ISSUERS: [&str; 2] = ["login.eveonline.com", "https://login.eveonline.com"];
/// Who else every token is for.
const AUDIENCE: &str = "EVE Online";
/// How far this computer's clock may be from EVE's, in seconds.
const LEEWAY: i64 = 60;
/// How long EVE's keys are taken as they were.
const KEYS: Duration = Duration::from_secs(3600);

/// What proves that who started a login is who ends it.
pub struct Proof {
    verifier: Token,
    challenge: String,
}

impl Proof {
    pub fn new() -> Result<Proof, Problem> {
        let verifier = random()?;
        let hash = digest::digest(&digest::SHA256, verifier.as_bytes());
        Ok(Proof {
            challenge: BASE64.encode(hash),
            verifier: Token::new(verifier),
        })
    }
}

/// 256 bits nobody can guess, as text.
pub fn random() -> Result<String, Problem> {
    let mut bytes = [0; 32];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| Problem::NoServer("no random numbers".into()))?;
    Ok(BASE64.encode(bytes))
}

/// What EVE gives for a login, or for a refresh token.
#[derive(Deserialize)]
pub struct Grant {
    #[serde(rename = "access_token")]
    pub access: Token,
    /// May be another one each time: the last one counts.
    #[serde(rename = "refresh_token")]
    pub refresh: Token,
    /// Seconds.
    pub expires_in: u64,
}

/// Why EVE gave nothing.
#[derive(Debug, PartialEq, Eq)]
pub enum Denied {
    /// `invalid_grant`: the user took the access back.
    TakenBack,
    NoAnswer,
}

/// Who a token is for, as EVE signed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    pub id: u64,
    pub name: String,
    pub scopes: Vec<String>,
}

pub struct Sso {
    server: String,
    client: reqwest::blocking::Client,
    keys: Mutex<Option<(Instant, Vec<Key>)>>,
}

impl Sso {
    pub fn new() -> Sso {
        Sso::of(&eve_api::fake_eve().unwrap_or_else(|| LOGIN.into()))
    }

    pub fn of(server: &str) -> Sso {
        Sso {
            server: server.into(),
            client: eve_api::careful_client(),
            keys: Mutex::default(),
        }
    }

    /// The page to log in on. None of it is a secret.
    pub fn page(&self, client_id: &str, scopes: &[&str], state: &str, proof: &Proof) -> String {
        let page = format!("{}/v2/oauth/authorize", self.server);
        let mut page = reqwest::Url::parse(&page).expect("an address of ours");
        page.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", REDIRECT)
            .append_pair("scope", &scopes.join(" "))
            .append_pair("state", state)
            .append_pair("code_challenge", &proof.challenge)
            .append_pair("code_challenge_method", "S256");
        page.into()
    }

    pub fn exchange(&self, client_id: &str, code: &Token, proof: &Proof) -> Result<Grant, Denied> {
        self.grant(&[
            ("grant_type", "authorization_code"),
            ("code", code.reveal()),
            ("client_id", client_id),
            ("code_verifier", proof.verifier.reveal()),
        ])
    }

    pub fn refresh(&self, client_id: &str, refresh: &Token) -> Result<Grant, Denied> {
        self.grant(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.reveal()),
            ("client_id", client_id),
        ])
    }

    /// Take the access back at EVE. False if it couldn't be told.
    pub fn revoke(&self, client_id: &str, refresh: &Token) -> bool {
        let form = [
            ("token_type_hint", "refresh_token"),
            ("token", refresh.reveal()),
            ("client_id", client_id),
        ];
        // One that doesn't count any more is as good as revoked.
        !matches!(self.post("revoke", &form), Err(Denied::NoAnswer))
    }

    fn grant(&self, form: &[(&str, &str)]) -> Result<Grant, Denied> {
        let answer = self.post("token", form)?.text();
        let answer = answer.map_err(|_| Denied::NoAnswer)?;
        // Why it can't be read could say what's in it.
        serde_json::from_str(&answer).map_err(|_| {
            eprintln!("EVE login: couldn't read the answer");
            Denied::NoAnswer
        })
    }

    fn post(
        &self,
        path: &str,
        form: &[(&str, &str)],
    ) -> Result<reqwest::blocking::Response, Denied> {
        #[derive(Deserialize)]
        struct Why {
            error: String,
        }
        let url = format!("{}/v2/oauth/{path}", self.server);
        let answer = self.client.post(url).form(form).send().map_err(|e| {
            eprintln!("EVE login: no answer: {}", e.without_url());
            Denied::NoAnswer
        })?;
        let status = answer.status();
        if status.is_success() {
            return Ok(answer);
        }
        eprintln!("EVE login: {path} answered {status}");
        let why: Option<Why> = answer.json().ok();
        Err(match why {
            Some(why) if status.is_client_error() && why.error == "invalid_grant" => {
                Denied::TakenBack
            }
            _ => Denied::NoAnswer,
        })
    }

    /// Who `access` is for, if EVE made it, for Dopamisk, and it still
    /// counts at `now` (Unix time).
    pub fn who(&self, access: &Token, client_id: &str, now: i64) -> Result<Who, Problem> {
        let mut keys = self.keys.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((asked, known)) = &*keys {
            let signed = signed(access, known);
            if signed.is_ok() && asked.elapsed() < KEYS {
                return check(signed?, client_id, now);
            }
        }
        // EVE may have new ones.
        let url = format!("{}/oauth/jwks", self.server);
        let answer = self.client.get(url).send().ok();
        let answer = answer.filter(|a| a.status().is_success());
        let new: Keys = answer
            .and_then(|a| a.json().ok())
            .ok_or(Problem::NoAnswer)?;
        let (_, known) = keys.insert((Instant::now(), new.keys));
        check(signed(access, known)?, client_id, now)
    }
}

#[derive(Deserialize)]
struct Keys {
    keys: Vec<Key>,
}

/// One of EVE's public keys (a JWK).
#[derive(Deserialize)]
struct Key {
    kid: Option<String>,
    alg: Option<String>,
    #[serde(flatten)]
    numbers: Numbers,
}

/// EVE signs with the first. It has one of the other kind, too.
#[derive(Deserialize)]
#[serde(untagged)]
enum Numbers {
    Rsa { n: String, e: String },
    Ec { x: String, y: String },
    Other {},
}

impl Key {
    /// Whether it signed `text`, the way this key does: a token can't choose
    /// another.
    fn signed(&self, text: &[u8], signature: &[u8]) -> bool {
        let verify = || match (&self.numbers, self.alg.as_deref()) {
            (Numbers::Rsa { n, e }, Some("RS256")) => {
                let (n, e) = (BASE64.decode(n).ok()?, BASE64.decode(e).ok()?);
                signature::RsaPublicKeyComponents { n, e }
                    .verify(&signature::RSA_PKCS1_2048_8192_SHA256, text, signature)
                    .ok()
            }
            (Numbers::Ec { x, y }, Some("ES256")) => {
                // A point as it is, not compressed.
                let mut point = vec![4];
                point.extend(BASE64.decode(x).ok()?);
                point.extend(BASE64.decode(y).ok()?);
                signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, point)
                    .verify(text, signature)
                    .ok()
            }
            _ => None,
        };
        verify().is_some()
    }
}

/// What a token says (a JWT's claims).
#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: OneOrMore,
    /// "CHARACTER:EVE:123".
    sub: String,
    name: String,
    exp: i64,
    /// Not there without scopes.
    #[serde(default)]
    scp: OneOrMore,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OneOrMore {
    One(String),
    More(Vec<String>),
}

impl Default for OneOrMore {
    fn default() -> Self {
        OneOrMore::More(Vec::new())
    }
}

impl OneOrMore {
    fn all(self) -> Vec<String> {
        match self {
            OneOrMore::One(one) => vec![one],
            OneOrMore::More(more) => more,
        }
    }
}

/// What `token` says, if one of `keys` signed it.
fn signed(token: &Token, keys: &[Key]) -> Result<Claims, Problem> {
    #[derive(Deserialize)]
    struct Header {
        alg: String,
        kid: Option<String>,
    }
    let read = || {
        let (text, signature) = token.reveal().rsplit_once('.')?;
        let (header, claims) = text.split_once('.')?;
        let header: Header = serde_json::from_slice(&BASE64.decode(header).ok()?).ok()?;
        let signature = BASE64.decode(signature).ok()?;
        let right = keys.iter().any(|key| {
            key.kid == header.kid
                && key.alg.as_ref() == Some(&header.alg)
                && key.signed(text.as_bytes(), &signature)
        });
        // Not read before that.
        right.then_some(())?;
        serde_json::from_slice(&BASE64.decode(claims).ok()?).ok()
    };
    read().ok_or(Problem::BadToken("EVE didn't sign it"))
}

fn check(claims: Claims, client_id: &str, now: i64) -> Result<Who, Problem> {
    if !ISSUERS.contains(&claims.iss.trim_end_matches('/')) {
        return Err(Problem::BadToken("it isn't from EVE"));
    }
    let aud = claims.aud.all();
    if ![client_id, AUDIENCE]
        .iter()
        .all(|a| aud.iter().any(|b| a == b))
    {
        return Err(Problem::BadToken("it isn't for Dopamisk"));
    }
    if claims.exp + LEEWAY <= now {
        return Err(Problem::BadToken(
            "it's too old: is this computer's clock right?",
        ));
    }
    let id = claims.sub.strip_prefix("CHARACTER:EVE:");
    let id = id.and_then(|id| id.parse().ok());
    Ok(Who {
        id: id.ok_or(Problem::BadToken("it isn't for a character"))?,
        name: claims.name,
        scopes: claims.scp.all(),
    })
}

/// [`Sso::who`], by these keys.
#[cfg(test)]
pub fn who_by(keys: &str, token: &str, client_id: &str, now: i64) -> Result<Who, Problem> {
    let keys: Keys = serde_json::from_str(keys).unwrap();
    let token = Token::new(token.into());
    check(signed(&token, &keys.keys)?, client_id, now)
}
