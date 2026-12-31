//! Logins against a made-up EVE, with made-up characters. Nothing here
//! asks the real one, or the real keyring.

use super::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use base64::Engine as _;
use ring::rand::SystemRandom;
use ring::signature::{self, EcdsaKeyPair, KeyPair as _};
use serde_json::json;
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};

const CLIENT: &str = "madeupclient";
const SCOPE: &str = "esi-location.read_location.v1";
const ANA: u64 = 7;

/// Signs as EVE does. Made for each test.
struct Signer(EcdsaKeyPair);

impl Signer {
    fn new() -> Signer {
        let kind = &signature::ECDSA_P256_SHA256_FIXED_SIGNING;
        let rng = SystemRandom::new();
        let key = EcdsaKeyPair::generate_pkcs8(kind, &rng).unwrap();
        Signer(EcdsaKeyPair::from_pkcs8(kind, key.as_ref(), &rng).unwrap())
    }

    fn keys(&self) -> String {
        let point = self.0.public_key().as_ref();
        let (x, y) = (BASE64.encode(&point[1..33]), BASE64.encode(&point[33..]));
        let key = json!({"kty": "EC", "alg": "ES256", "kid": "k", "x": x, "y": y});
        // One nobody knows how to use does no harm.
        json!({"keys": [{"kty": "odd", "kid": "k"}, key], "more": true}).to_string()
    }

    fn sign(&self, header: serde_json::Value, claims: &serde_json::Value) -> Token {
        let part = |v: &serde_json::Value| BASE64.encode(v.to_string());
        let text = format!("{}.{}", part(&header), part(claims));
        let signature = self.0.sign(&SystemRandom::new(), text.as_bytes()).unwrap();
        Token::new(format!("{text}.{}", BASE64.encode(signature)))
    }

    fn token(&self, claims: &serde_json::Value) -> Token {
        self.sign(json!({"alg": "ES256", "kid": "k"}), claims)
    }
}

fn claims(id: u64, name: &str) -> serde_json::Value {
    json!({
        "iss": "https://login.eveonline.com",
        "aud": [CLIENT, "EVE Online"],
        "sub": format!("CHARACTER:EVE:{id}"),
        "name": name,
        "exp": now() + 1200,
        "scp": [SCOPE],
    })
}

/// What the made-up EVE does.
struct Eve {
    signer: Signer,
    claims: serde_json::Value,
    /// The refresh token that counts now, and how many it gave.
    refresh: String,
    given: usize,
    /// Give another refresh token each time.
    rotates: bool,
    offline: bool,
    /// What another Dopamisk does while EVE answers.
    meanwhile: Option<Box<dyn Fn() + Send>>,
    /// ESI takes access tokens only from this one on.
    from: usize,
    max_age: u32,
    docked: bool,
    /// Pages of two assets each, and how many times there were new ones.
    pages: usize,
    lists: usize,
    /// There's a new list once so many pages were asked for.
    new_list_after: Option<usize>,
    /// All that was asked: the path, the authorization, the body.
    asked: Vec<(String, String, String)>,
}

impl Eve {
    fn answer(&mut self, path: &str, authorization: &str, body: &str) -> (u16, String, String) {
        self.asked
            .push((path.into(), authorization.into(), body.into()));
        let plain = |status, body: String| (status, String::new(), body);
        let has = |part: String| body.split('&').any(|p| p == part);
        if self.offline {
            return plain(503, "down".into());
        }
        match path {
            "/oauth/jwks" => plain(200, self.signer.keys()),
            "/v2/oauth/token" => {
                let good =
                    has("code=thecode".into()) || has(format!("refresh_token={}", self.refresh));
                if !good {
                    return plain(400, r#"{"error":"invalid_grant"}"#.into());
                }
                if let Some(meanwhile) = &self.meanwhile {
                    meanwhile();
                }
                self.given += 1;
                if self.rotates {
                    self.refresh = format!("refresh{}", self.given);
                }
                self.claims["given"] = self.given.into();
                let access = self.signer.token(&self.claims);
                let grant = json!({
                    "access_token": access.reveal(),
                    "refresh_token": self.refresh,
                    "expires_in": 1199,
                    "token_type": "Bearer",
                });
                plain(200, grant.to_string())
            }
            "/v2/oauth/revoke" => {
                self.refresh = "none".into();
                plain(200, String::new())
            }
            "/characters/7/location" => {
                let claims = authorization.split('.').nth(1).unwrap_or_default();
                let claims = BASE64.decode(claims).unwrap_or_default();
                let claims: serde_json::Value = serde_json::from_slice(&claims).unwrap_or_default();
                if claims["given"].as_u64().unwrap_or(0) < self.from as u64 {
                    return plain(401, r#"{"error":"token"}"#.into());
                }
                let mut place = json!({"solar_system_id": 30000142});
                if self.docked {
                    place["station_id"] = 60003760.into();
                }
                let max_age = format!("Cache-Control: max-age={}\r\n", self.max_age);
                (200, max_age, place.to_string())
            }
            "/characters/7/fleet" => match self.docked {
                true => plain(404, r#"{"error":"Character is not in a fleet"}"#.into()),
                false => plain(200, r#"{"role":"squad_commander"}"#.into()),
            },
            way if way.starts_with("/ui/autopilot/waypoint?") => plain(204, String::new()),
            "/characters/7/assets/names" => plain(200, r#"[{"item_id":1,"name":"Box"}]"#.into()),
            "/universe/structures/1" => plain(403, r#"{"error":"Forbidden"}"#.into()),
            _ => match path.strip_prefix("/characters/7/assets?page=") {
                Some(page) => {
                    let asked = self.asked.iter().filter(|a| a.0.contains("page=")).count();
                    if self.new_list_after.is_some_and(|after| asked > after) {
                        self.new_list_after = None;
                        self.lists += 1;
                    }
                    let first = page.parse::<usize>().unwrap() * 2 + self.lists * 100;
                    let headers = format!(
                        "Cache-Control: max-age=60\r\nX-Pages: {}\r\n\
                         Last-Modified: Fri, 18 Dec 2026 10:00:0{} GMT\r\n",
                        self.pages, self.lists
                    );
                    (200, headers, json!([first, first + 1]).to_string())
                }
                None => plain(404, "{}".into()),
            },
        }
    }
}

fn serve(mut stream: TcpStream, eve: &Mutex<Eve>) -> Option<()> {
    let mut request = Vec::new();
    let mut part = [0; 4096];
    let (head, body) = loop {
        let n = stream.read(&mut part).ok().filter(|n| *n > 0)?;
        request.extend_from_slice(&part[..n]);
        let text = String::from_utf8_lossy(&request).into_owned();
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            continue;
        };
        let length = head.lines().find_map(|l| {
            let (name, value) = l.split_once(": ")?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.parse::<usize>().ok())?
        });
        if body.len() >= length.unwrap_or(0) {
            break (head.to_string(), body.to_string());
        }
    };
    let path = head.split(' ').nth(1)?.to_string();
    let authorization = head
        .lines()
        .find_map(|l| l.strip_prefix("authorization: Bearer "));
    let (status, headers, body) = lock(eve).answer(&path, authorization.unwrap_or_default(), &body);
    let answer = format!(
        "HTTP/1.1 {status} So\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(answer.as_bytes()).ok()
}

#[derive(Default)]
struct Drawer {
    records: Mutex<Vec<Record>>,
    /// What every use of it says.
    trouble: Mutex<Option<Problem>>,
}

impl Keep for Arc<Drawer> {
    fn unlock(&self) -> Result<(), Problem> {
        lock(&self.trouble).clone().map_or(Ok(()), Err)
    }
    fn all(&self) -> Result<Vec<Record>, Problem> {
        self.unlock()?;
        Ok(lock(&self.records).clone())
    }
    fn read(&self, id: u64) -> Result<Option<Record>, Problem> {
        Ok(self.all()?.into_iter().find(|r| r.id == id))
    }
    fn write(&self, record: &Record) -> Result<(), Problem> {
        self.remove(record.id)?;
        lock(&self.records).push(record.clone());
        Ok(())
    }
    fn remove(&self, id: u64) -> Result<(), Problem> {
        self.unlock()?;
        lock(&self.records).retain(|r| r.id != id);
        Ok(())
    }
}

impl Logins {
    /// These, in a keyring of their own and with access tokens, at a made-up
    /// ESI.
    pub fn made_up(esi: &str, logins: &[Login]) -> Logins {
        let drawer = Arc::new(Drawer::default());
        let mut held = HashMap::new();
        for login in logins {
            lock(&drawer.records).push(Record {
                id: login.id,
                name: login.name.clone(),
                scopes: login.scopes.clone(),
                client_id: CLIENT.into(),
                refresh: Some(Token::new("refresh0".into())),
                older: Vec::new(),
            });
            let access = Access {
                token: Token::new(format!("access{}", login.id)),
                until: Instant::now() + Duration::from_secs(600),
                scopes: login.scopes.clone(),
            };
            let one = Held {
                access: Some(access),
                ..Held::default()
            };
            held.insert(login.id, Arc::new(Mutex::new(one)));
        }
        let logins = Logins {
            api: Box::leak(Box::new(Api::of(esi))),
            sso: Sso::of(esi),
            keep: Box::new(drawer),
            client_id: || Some(CLIENT.into()),
            held: Mutex::new(held),
            known: Mutex::default(),
        };
        logins.look();
        logins
    }
}

struct World {
    eve: Arc<Mutex<Eve>>,
    drawer: Arc<Drawer>,
    logins: Logins,
}

/// Ana is logged in, with a refresh token and no access token yet.
fn world() -> World {
    let eve = Arc::new(Mutex::new(Eve {
        signer: Signer::new(),
        claims: claims(ANA, "Ana Prime"),
        refresh: "refresh0".into(),
        given: 0,
        rotates: false,
        offline: false,
        meanwhile: None,
        from: 0,
        max_age: 60,
        docked: true,
        pages: 3,
        lists: 0,
        new_list_after: None,
        asked: Vec::new(),
    }));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let shared = eve.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let eve = shared.clone();
            std::thread::spawn(move || serve(stream, &eve));
        }
    });
    let drawer = Arc::new(Drawer::default());
    lock(&drawer.records).push(Record {
        id: ANA,
        name: "Ana Prime".into(),
        scopes: vec![SCOPE.into()],
        client_id: CLIENT.into(),
        refresh: Some(Token::new("refresh0".into())),
        older: Vec::new(),
    });
    let logins = Logins {
        api: Box::leak(Box::new(Api::of(&server))),
        sso: Sso::of(&server),
        keep: Box::new(drawer.clone()),
        client_id: || Some(CLIENT.into()),
        held: Mutex::default(),
        known: Mutex::default(),
    };
    World {
        eve,
        drawer,
        logins,
    }
}

impl World {
    fn ask(&self) -> Result<serde_json::Value, Problem> {
        self.logins.get(ANA, Use::Docked, "characters/7/location")
    }

    fn asked(&self, path: &str) -> usize {
        let eve = lock(&self.eve);
        eve.asked.iter().filter(|(p, ..)| p == path).count()
    }

    fn kept(&self) -> Option<Token> {
        self.drawer.read(ANA).unwrap().unwrap().refresh
    }
}

/// Another Dopamisk is about to stop this one: a refresh token EVE gives now
/// would be lost.
#[test]
fn no_token_is_renewed_while_the_logins_are_held() {
    let world = &world();
    world.ask().unwrap();
    let mine = || lock(&world.logins.held)[&ANA].clone();
    let one = mine();
    let (held, is_held) = mpsc::channel();
    let (go_on, ended) = mpsc::channel::<()>();
    std::thread::scope(|threads| {
        // One that's asking EVE is waited for.
        let asking = lock(&one);
        let long = Duration::from_secs(60);
        threads.spawn(move || world.logins.hold(&held, &ended, long));
        let soon = Duration::from_millis(100);
        assert!(is_held.recv_timeout(soon).is_err());
        drop(asking);
        is_held.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(one.try_lock().is_err() && world.logins.held.try_lock().is_err());
        drop(go_on);
    });
    world.ask().unwrap();
}

#[test]
fn the_logins_are_not_held_for_good() {
    let world = world();
    let (held, _is_held) = mpsc::channel();
    let (_go_on, ended) = mpsc::channel();
    world.logins.hold(&held, &ended, Duration::from_millis(10));
    world.ask().unwrap();
}

#[test]
fn what_the_keyring_did_not_take_is_tried_again_before_a_restart() {
    // What the keyring has by then: the same, or a login made elsewhere.
    for (has, keeps) in [("refresh0", "unkept"), ("elsewhere", "elsewhere")] {
        let world = world();
        let one = world.logins.held(ANA);
        lock(&one).unkept = Some((CLIENT.into(), Token::new("unkept".into())));
        lock(&one).kept = Some(Token::new("refresh0".into()));
        lock(&world.drawer.records)[0].refresh = Some(Token::new(has.into()));
        let (held, _is_held) = mpsc::channel();
        let (go_on, ended) = mpsc::channel();
        drop(go_on);
        world.logins.hold(&held, &ended, Duration::ZERO);
        assert_eq!(world.kept().unwrap().reveal(), keeps);
        assert!(lock(&one).unkept.is_none());
    }
}

/// Log in as the browser and the user would: the page, then the callback.
fn log_in(world: &World, code: &str) -> Result<Login, Problem> {
    let callback = Callback::open(0).unwrap();
    let port = callback.port();
    let waiting = world.logins.waiting(CLIENT.into(), callback).unwrap();
    let page = reqwest::Url::parse(&waiting.page).unwrap();
    let of = |name: &str| {
        let value = page.query_pairs().find(|(n, _)| n == name);
        value.unwrap().1.into_owned()
    };
    assert_eq!(of("redirect_uri"), "http://localhost:17865/callback");
    assert_eq!(of("response_type"), "code");
    assert_eq!(of("code_challenge_method"), "S256");
    assert_eq!(
        (of("client_id"), of("scope")),
        (CLIENT.into(), Use::all_scopes().join(" "))
    );
    let (state, challenge) = (of("state"), of("code_challenge"));
    let code = code.to_string();
    let browser = std::thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let request = format!(
            "GET /callback?code={code}&state={state} HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut page = String::new();
        let _ = stream.read_to_string(&mut page);
    });
    let answered = waiting.wait(&AtomicBool::new(false)).unwrap();
    let login = world.logins.finish(answered);
    browser.join().unwrap();
    // The proof is the one the page was opened with.
    let eve = lock(&world.eve);
    let (_, _, body) = eve.asked.iter().find(|a| a.0 == "/v2/oauth/token").unwrap();
    let verifier = body
        .split('&')
        .find_map(|p| p.strip_prefix("code_verifier="));
    let hash = ring::digest::digest(&ring::digest::SHA256, verifier.unwrap().as_bytes());
    assert_eq!(BASE64.encode(hash), challenge);
    assert!(!body.contains("secret"));
    login
}

#[test]
fn a_client_id_of_ones_own_is_read_or_refused() {
    assert_eq!(own_client_id(" abc123\n"), Some("abc123".into()));
    for bad in ["", "\n", "abc 123", "abc&scope=all", &"a".repeat(65)] {
        assert_eq!(own_client_id(bad), None, "{bad}");
    }
    assert_eq!(own_client_id(CLIENT_ID), Some(CLIENT_ID.into()));
}

#[test]
fn a_login_is_kept_and_used() {
    let world = world();
    lock(&world.drawer.records).clear();
    let login = log_in(&world, "thecode").unwrap();
    assert_eq!((login.id, login.name.as_str()), (ANA, "Ana Prime"));
    assert!(login.allows(Use::Docked));
    assert_eq!(world.logins.known().of("ana prime"), Some(&login));
    assert_eq!(world.kept().unwrap().reveal(), "refresh0");
    assert_eq!(world.ask().unwrap()["station_id"], 60003760);
    // With the token of the login itself.
    assert_eq!(world.asked("/v2/oauth/token"), 1);
}

#[test]
fn a_login_with_a_bad_code_changes_nothing() {
    let world = world();
    let before = world.kept();
    assert_eq!(log_in(&world, "bad"), Err(Problem::NoAnswer));
    assert_eq!(world.kept(), before);
}

#[test]
fn an_answer_that_counts_is_not_asked_for_again() {
    let world = world();
    for _ in 0..3 {
        assert_eq!(world.ask().unwrap()["solar_system_id"], 30000142);
    }
    assert_eq!(world.asked("/characters/7/location"), 1);
    assert_eq!(world.asked("/v2/oauth/token"), 1);
    assert_eq!(world.asked("/oauth/jwks"), 1);
    // Many at the same time are one, too.
    let world = self::world();
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| world.ask().unwrap());
        }
    });
    assert_eq!(world.asked("/characters/7/location"), 1);
    assert_eq!(world.asked("/v2/oauth/token"), 1);
}

#[test]
fn the_newest_refresh_token_is_kept() {
    let world = world();
    lock(&world.eve).rotates = true;
    world.ask().unwrap();
    assert_eq!(world.kept().unwrap().reveal(), "refresh1");
    // ESI doesn't take the access token any more: another one, once.
    let mut eve = lock(&world.eve);
    (eve.from, eve.max_age) = (2, 0);
    drop(eve);
    world.logins.api.forget(ANA);
    world.ask().unwrap();
    assert_eq!(world.kept().unwrap().reveal(), "refresh2");
    lock(&world.eve).from = 99;
    assert_eq!(world.ask(), Err(Problem::NoAnswer));
    assert_eq!(world.asked("/v2/oauth/token"), 3);
}

#[test]
fn a_refresh_token_the_keyring_did_not_take_is_not_lost() {
    let world = world();
    lock(&world.eve).rotates = true;
    let held = world.logins.held(ANA);
    // As it is after the keyring failed when that one came.
    lock(&held).unkept = Some((CLIENT.into(), Token::new("refresh0".into())));
    lock(&world.drawer.records)[0].refresh = Some(Token::new("old".into()));
    world.ask().unwrap();
    assert_eq!(world.kept().unwrap().reveal(), "refresh1");
    assert!(lock(&held).unkept.is_none());
}

#[test]
fn access_taken_back_is_said_and_not_tried_again() {
    let world = world();
    lock(&world.eve).refresh = "another".into();
    assert_eq!(world.ask(), Err(Problem::TakenBack));
    assert_eq!(world.ask(), Err(Problem::TakenBack));
    assert_eq!(world.asked("/v2/oauth/token"), 1);
    let known = world.logins.known();
    let login = known.of("Ana Prime").unwrap();
    assert!(login.taken_back && !login.allows(Use::Docked));
    assert_eq!(world.kept(), None);
}

#[test]
fn another_dopamisk_may_have_used_the_refresh_token() {
    let world = world();
    lock(&world.eve).refresh = "newer".into();
    let held = world.logins.held(ANA);
    lock(&held).unkept = Some((CLIENT.into(), Token::new("older".into())));
    lock(&world.drawer.records)[0].refresh = Some(Token::new("newer".into()));
    world.ask().unwrap();
    assert_eq!(world.asked("/v2/oauth/token"), 2);
    assert_eq!(world.kept().unwrap().reveal(), "newer");
}

#[test]
fn an_offline_eve_takes_no_login_away() {
    let world = world();
    lock(&world.eve).offline = true;
    assert_eq!(world.ask(), Err(Problem::NoAnswer));
    assert_eq!(world.ask(), Err(Problem::NoAnswer));
    assert_eq!(world.asked("/v2/oauth/token"), 1, "not again at once");
    assert!(world.kept().is_some());
}

#[test]
fn a_login_without_a_scope_says_so_and_one_for_another_is_refused() {
    let world = world();
    lock(&world.eve).claims["scp"] = json!("publicData");
    assert_eq!(world.ask(), Err(Problem::Lacks(Use::Docked)));
    let world = self::world();
    lock(&world.eve).claims["sub"] = json!("CHARACTER:EVE:8");
    assert!(matches!(world.ask(), Err(Problem::BadToken(_))));
    assert_eq!(world.asked("/characters/7/location"), 0);
}

#[test]
fn a_use_needs_all_of_its_scopes() {
    let mut login = Login::made_up(ANA, "Ana Prime", &Use::ALL);
    assert!(Use::ALL.iter().all(|u| login.allows(*u)));
    login.scopes.retain(|s| !s.contains("alliances"));
    assert!(!login.allows(Use::Contacts) && login.allows(Use::Docked));
}

/// Ana, who allowed everything.
fn world_of_all() -> World {
    let world = world();
    lock(&world.eve).claims["scp"] = json!(Use::all_scopes());
    world
}

#[test]
fn a_list_has_all_its_pages_once() {
    let world = world_of_all();
    let list = || {
        let path = "characters/7/assets";
        world.logins.list::<u64>(ANA, Use::Assets, path)
    };
    let all = list().unwrap();
    assert_eq!(all.items, [2, 3, 4, 5, 6, 7]);
    assert_eq!(all.modified, Some(1_797_588_000));
    assert!(all.until > Instant::now());
    list().unwrap();
    let pages = || {
        lock(&world.eve)
            .asked
            .iter()
            .filter(|a| a.0.contains("page="))
            .count()
    };
    assert_eq!(pages(), 3, "what still counts isn't asked for again");
    // One that changes between two pages is read again, whole.
    world.logins.api.forget(ANA);
    lock(&world.eve).new_list_after = Some(4);
    assert_eq!(list().unwrap().items, [102, 103, 104, 105, 106, 107]);
    // One page.
    world.logins.api.forget(ANA);
    lock(&world.eve).pages = 1;
    assert_eq!(list().unwrap().items, [102, 103]);
}

#[test]
fn what_a_character_may_not_see_is_told_from_no_answer() {
    let world = world_of_all();
    let ask = || -> Result<serde_json::Value, Problem> {
        let path = "universe/structures/1";
        world.logins.get(ANA, Use::Structures, path)
    };
    assert_eq!(ask(), Err(Problem::Forbidden));
    assert_eq!(ask(), Err(Problem::Forbidden));
    assert_eq!(world.asked("/universe/structures/1"), 1);
}

#[test]
fn a_structure_that_is_gone_is_told_from_no_answer() {
    let world = world_of_all();
    let ask = |id| world.logins.structure::<serde_json::Value>(ANA, id);
    assert_eq!(ask(2), Err(Problem::Nothing));
    assert_eq!(ask(1), Err(Problem::Forbidden));
}

#[test]
fn things_are_sent_as_the_character_and_not_kept() {
    let world = world_of_all();
    let way = "ui/autopilot/waypoint?destination_id=60003760";
    for _ in 0..2 {
        assert_eq!(world.logins.act(ANA, Use::Waypoints, way), Ok(()));
    }
    assert_eq!(world.asked(&format!("/{way}")), 2);
    let names = "characters/7/assets/names";
    let named: serde_json::Value =
        (world.logins.post(ANA, Use::Assets, names, &json!([1]))).unwrap();
    assert_eq!(named[0]["name"], "Box");
    let eve = lock(&world.eve);
    let (_, token, body) = eve.asked.last().unwrap();
    assert_eq!(body, "[1]");
    assert!(!token.is_empty());
    drop(eve);
    // What wasn't allowed isn't even sent.
    let world = self::world();
    let sent = world.logins.act(ANA, Use::Waypoints, way);
    assert_eq!(sent, Err(Problem::Lacks(Use::Waypoints)));
    assert_eq!(world.asked(&format!("/{way}")), 0);
}

#[test]
fn a_destination_is_set_for_those_in_the_game() {
    use crate::waypoint::{send, Ask, Trouble, Way};
    let world = world_of_all();
    let ben = Record {
        id: 8,
        name: "Ben".into(),
        ..world.drawer.read(ANA).unwrap().unwrap()
    };
    world.drawer.write(&ben).unwrap();
    let ask = |way, who, positions| Ask {
        way,
        end: None,
        who,
        positions,
    };
    let clients = ["ana prime".to_string(), "Cid".to_string()];
    let name = |n: &str| n.to_string();
    let three = vec![name("Ana Prime"), name("Ben"), name("Cid")];
    let all = ask(Way::Set(60003760), three, Vec::new());
    let went = send(&world.logins, &all, Some(&clients)).unwrap();
    assert_eq!(
        went,
        [
            (name("Ana Prime"), Ok(())),
            (name("Ben"), Err(Trouble::NoClient)),
            (name("Cid"), Err(Trouble::Login(Problem::NotLoggedIn))),
        ]
    );
    let sent = || {
        let eve = lock(&world.eve);
        let sent = eve.asked.iter().map(|a| a.0.clone());
        sent.filter(|p| p.contains("waypoint")).collect::<Vec<_>>()
    };
    assert_eq!(sent().len(), 1);
    assert!(sent()[0].contains("destination_id=60003760&clear_other_waypoints=true"));
    // Somebody has to be in the game.
    let went = send(&world.logins, &all, Some(&[])).unwrap();
    assert!(went.iter().all(|w| w.1 == Err(Trouble::NoClient)) && went.len() == 3);
    // Cleared by going where she is, once that's known.
    let one = |positions| ask(Way::Clear, vec![name("Ana Prime")], positions);
    let went = send(&world.logins, &one(Vec::new()), None).unwrap();
    assert_eq!(went[0].1, Err(Trouble::NobodyKnowsWhere));
    let jita = crate::eve_data::universe().find("Jita").unwrap();
    let went = send(&world.logins, &one(vec![(name("Ana Prime"), jita)]), None);
    assert_eq!(went.unwrap()[0].1, Ok(()));
    assert!(sent()[1].contains("destination_id=30000142&clear_other_waypoints=true"));
    *lock(&world.drawer.trouble) = Some(Problem::NoKeyring);
    world.logins.look();
    let went = send(&world.logins, &all, Some(&clients));
    assert_eq!(went, Err(Problem::NoKeyring));
}

#[test]
fn logging_out_revokes_and_forgets() {
    let world = world();
    world.ask().unwrap();
    assert_eq!(world.logins.log_out(ANA), Ok(true));
    assert!(lock(&world.drawer.records).is_empty());
    assert_eq!(world.logins.known(), Known::Read(Vec::new()));
    let revoked = lock(&world.eve).asked.last().unwrap().clone();
    assert_eq!(revoked.0, "/v2/oauth/revoke");
    assert!(revoked.2.contains("token=refresh0") && revoked.2.contains(CLIENT));
    assert_eq!(world.ask(), Err(Problem::NotLoggedIn));
    // EVE can't be told: it's gone here all the same.
    let world = self::world();
    lock(&world.eve).offline = true;
    assert_eq!(world.logins.log_out(ANA), Ok(false));
    assert!(lock(&world.drawer.records).is_empty());
}

#[test]
fn a_log_out_elsewhere_counts_before_something_is_kept() {
    let world = world();
    assert!(world.logins.still_has(ANA));
    assert_eq!(world.logins.still_in(&[ANA + 1, ANA]), [ANA]);
    lock(&world.drawer.records).clear();
    assert!(!world.logins.still_has(ANA), "another Dopamisk did it");
    assert!(!self::world().logins.still_has(ANA + 1));
}

#[test]
fn a_refresh_does_not_undo_a_log_out_elsewhere() {
    let world = world();
    let drawer = world.drawer.clone();
    let mut eve = lock(&world.eve);
    eve.rotates = true;
    eve.meanwhile = Some(Box::new(move || lock(&drawer.records).clear()));
    drop(eve);
    assert_eq!(world.ask(), Err(Problem::NotLoggedIn));
    assert!(lock(&world.drawer.records).is_empty());
    let revoked = lock(&world.eve).asked.last().unwrap().clone();
    assert_eq!(revoked.0, "/v2/oauth/revoke");
    assert!(revoked.2.contains("token=refresh1"));
}

#[test]
fn a_refresh_does_not_undo_a_login_elsewhere() {
    let world = world();
    let drawer = world.drawer.clone();
    let mut eve = lock(&world.eve);
    eve.rotates = true;
    eve.meanwhile = Some(Box::new(move || {
        lock(&drawer.records)[0].refresh = Some(Token::new("newer".into()));
    }));
    drop(eve);
    world.ask().unwrap();
    assert_eq!(world.kept().unwrap().reveal(), "newer");
    // The other one counts still: Log Out ends it too.
    let older = lock(&world.drawer.records)[0].older.clone();
    assert_eq!(older, [Token::new("refresh1".into())]);
}

#[test]
fn a_token_the_keyring_did_not_take_is_revoked_too() {
    for log_out in [true, false] {
        let world = world();
        let held = world.logins.held(ANA);
        lock(&held).unkept = Some((CLIENT.into(), Token::new("unkept".into())));
        // Logged out in another Dopamisk.
        lock(&world.drawer.records).clear();
        if log_out {
            assert_eq!(world.logins.log_out(ANA), Ok(true));
        } else {
            assert_eq!(world.ask(), Err(Problem::NotLoggedIn));
        }
        let eve = lock(&world.eve);
        let (path, _, body) = eve.asked.last().unwrap();
        assert!(path.ends_with("revoke") && body.contains("token=unkept"));
    }
}

#[test]
fn a_login_goes_on_with_the_application_it_was_given_to() {
    let world = world();
    lock(&world.drawer.records)[0].client_id = "before".into();
    // The made-up EVE signs for CLIENT, so the answer isn't taken.
    assert!(world.ask().is_err());
    world.logins.log_out(ANA).unwrap();
    let eve = lock(&world.eve);
    let sent = |path: &str| eve.asked.iter().find(|a| a.0 == path).unwrap().2.clone();
    assert!(sent("/v2/oauth/token").contains("client_id=before"));
    assert!(sent("/v2/oauth/revoke").contains("client_id=before"));
}

#[test]
fn logging_out_revokes_earlier_logins_too() {
    let world = world();
    lock(&world.eve).rotates = true;
    log_in(&world, "thecode").unwrap();
    assert_eq!(world.asked("/v2/oauth/revoke"), 0);
    assert_eq!(world.kept().unwrap().reveal(), "refresh1");
    assert_eq!(world.logins.log_out(ANA), Ok(true));
    let eve = lock(&world.eve);
    for token in ["token=refresh0", "token=refresh1"] {
        let revoked = |a: &&(String, String, String)| a.0.ends_with("revoke");
        assert!(eve
            .asked
            .iter()
            .filter(revoked)
            .any(|a| a.2.contains(token)));
    }
}

#[test]
fn a_login_that_is_not_kept_is_revoked() {
    let world = world();
    lock(&world.eve).claims["iss"] = json!("https://login.evil.example");
    assert!(matches!(
        log_in(&world, "thecode"),
        Err(Problem::BadToken(_))
    ));
    assert_eq!(world.asked("/v2/oauth/revoke"), 1);
}

#[test]
fn what_esi_did_not_answer_is_not_asked_again_at_once() {
    let world = world();
    world.ask().unwrap();
    world.logins.api.forget(ANA);
    lock(&world.eve).offline = true;
    for _ in 0..3 {
        assert_eq!(world.ask(), Err(Problem::NoAnswer));
    }
    assert_eq!(world.asked("/characters/7/location"), 2);
}

#[test]
fn without_a_keyring_nothing_is_started() {
    let world = world();
    *lock(&world.drawer.trouble) = Some(Problem::NoKeyring);
    assert_eq!(world.logins.start().err(), Some(Problem::NoKeyring));
    assert_eq!(world.logins.look(), Known::Trouble(Problem::NoKeyring));
    assert_eq!(world.ask(), Err(Problem::NoKeyring));
    assert!(lock(&world.eve).asked.is_empty());
}

#[test]
fn only_a_token_eve_signed_for_dopamisk_counts() {
    let world = world();
    let signer = Signer::new();
    let who = |token: &Token| world.logins.sso.who(token, CLIENT, now());
    let good = claims(ANA, "Ana Prime");
    let sign = |claims: &serde_json::Value| lock(&world.eve).signer.token(claims);
    let ana = Who {
        id: ANA,
        name: "Ana Prime".into(),
        scopes: vec![SCOPE.into()],
    };
    assert_eq!(who(&sign(&good)), Ok(ana));
    for (name, value) in [
        ("iss", json!("https://login.evil.example")),
        ("aud", json!([CLIENT])),
        ("aud", json!("EVE Online")),
        ("aud", json!(["another", "EVE Online"])),
        ("exp", json!(now() - 120)),
        ("sub", json!("CORPORATION:EVE:7")),
        ("sub", json!("CHARACTER:EVE:")),
    ] {
        let mut bad = good.clone();
        bad[name] = value;
        assert!(
            matches!(who(&sign(&bad)), Err(Problem::BadToken(_))),
            "{bad}"
        );
    }
    let is_bad = |token: Token| assert!(matches!(who(&token), Err(Problem::BadToken(_))));
    // Signed by somebody else, by nobody, or changed since.
    is_bad(signer.token(&good));
    let sign_as = |header| lock(&world.eve).signer.sign(header, &good);
    is_bad(sign_as(json!({"alg": "none", "kid": "k"})));
    is_bad(sign_as(json!({"alg": "HS256", "kid": "k"})));
    is_bad(sign_as(json!({"alg": "ES256", "kid": "other"})));
    let token = sign(&good);
    let (text, signature) = token.reveal().rsplit_once('.').unwrap();
    is_bad(Token::new(format!("{text}.")));
    let (header, _) = text.split_once('.').unwrap();
    let other = BASE64.encode(claims(8, "Ben").to_string());
    is_bad(Token::new(format!("{header}.{other}.{signature}")));
    is_bad(Token::new("not.a.token".into()));
    is_bad(Token::new(String::new()));
}

/// Signed with RSA, as EVE does, by a key made for this and thrown away.
#[test]
fn a_token_signed_with_rsa_is_read() {
    const N: &str = "q6TPlc2ZaGniHb7Zi3LmVa4BX_hgaYaECvZUmjlRzRBLRdCGhwFiP7saYsOwh-RBKX\
     BXOBNZt7MoCHJB92OTv6QqMOwxjub87tyP22IUCaZfS1Ww8oGJFsylGqdhIR3wl4Q_\
     RCneiSSRyr3j6mwOQINNMrrvPDw3Hko5Qb20ronofN1XhPC_fuR4xxRr09Ptx3Hx8w\
     bSemb6ql6bscSV_kBx8fGGXd3W5nRjlsliwUwAlJkjm7rot1mLyf24GeMkw_1tcWN_\
     SMQb1TJlBvvA2uRR4ujTh57u53M6SRWJC392Vcm9ghJi7_bvLVjcc_i65csq3eCGQs\
     WZmB2kGey9FQ";
    const TOKEN: &str = "eyJhbGciOiJSUzI1NiIsImtpZCI6IkpXVC1TaWduYXR1cmUtS2V5IiwidHlwIjoiSl\
     dUIn0.eyJzY3AiOiJlc2ktbG9jYXRpb24ucmVhZF9sb2NhdGlvbi52MSIsImp0aSI6\
     Im1hZGUtdXAiLCJraWQiOiJKV1QtU2lnbmF0dXJlLUtleSIsInN1YiI6IkNIQVJBQ1\
     RFUjpFVkU6NyIsImF6cCI6Im1hZGV1cGNsaWVudCIsInRlbmFudCI6InRyYW5xdWls\
     aXR5IiwidGllciI6ImxpdmUiLCJyZWdpb24iOiJ3b3JsZCIsImF1ZCI6WyJtYWRldX\
     BjbGllbnQiLCJFVkUgT25saW5lIl0sIm5hbWUiOiJBbmEgUHJpbWUiLCJvd25lciI6\
     Im1hZGUtdXAiLCJleHAiOjIwMDAwMDEyMDAsImlhdCI6MjAwMDAwMDAwMCwiaXNzIj\
     oiaHR0cHM6Ly9sb2dpbi5ldmVvbmxpbmUuY29tIn0.mAzWX6VEt6jKDecZT_1OjSFu\
     vAfSso0sVp6h65AkphVmOp2otH7W9AxIF7uAG3rT85TY8MgArbD99stnxEORbAzcuj\
     EKiZbEGyreFxWJYF4K9226kEwRLOgyQz5qSDka0j-\
     WODIgYFG2Pb2p5Pjx22qbCrvVIUZzMjXU_P-\
     8qzXtSO2OThwDX9jLvbofkvW0oc3NFClcVbTJ2km-MvzrOesJS-\
     JMpcsaHMW0feU275b53XVmkfT_WjBgmZ24e-nt6Xs2eQ-0VIwFpZsHZKkCd-\
     no09qRW35MB1Y0Pvdyyh5_lqIMU4fWgS-va9GChknMRtKeQyFPW9WTd8NZt6dorw";
    let keys = json!({"keys": [{
        "kty": "RSA", "alg": "RS256", "kid": "JWT-Signature-Key", "use": "sig",
        "e": "AQAB", "n": N,
    }]});
    let who = sso::who_by(&keys.to_string(), TOKEN, CLIENT, 2_000_000_000).unwrap();
    assert_eq!((who.id, who.name.as_str()), (ANA, "Ana Prime"));
    assert_eq!(who.scopes, [SCOPE]);
    let late = sso::who_by(&keys.to_string(), TOKEN, CLIENT, 2_000_001_300);
    assert!(matches!(late, Err(Problem::BadToken(_))));
    let none = keys.to_string().replace("RS256", "ES256");
    assert!(sso::who_by(&none, TOKEN, CLIENT, 2_000_000_000).is_err());
}

#[test]
fn what_may_not_be_there_is_no_trouble() {
    let world = world();
    let find = |path| {
        let found: Result<Option<serde_json::Value>, _> = world.logins.find(ANA, Use::Docked, path);
        found
    };
    let other = world
        .logins
        .find::<serde_json::Value>(ANA, Use::Fleet, "characters/7/fleet");
    assert_eq!(other, Err(Problem::Lacks(Use::Fleet)), "an old login");
    assert_eq!(find("characters/7/fleet"), Ok(None));
    // Those who count on it hear that there's no answer, as ever.
    assert_eq!(
        world
            .logins
            .get::<serde_json::Value>(ANA, Use::Docked, "characters/7/nowhere"),
        Err(Problem::NoAnswer)
    );
    assert_eq!(find("universe/structures/1"), Err(Problem::Forbidden));
}

#[test]
fn another_order_is_no_other_login() {
    let ana = Login::made_up(1, "Ana Prime", &Use::ALL);
    let ben = Login::made_up(2, "Ben Sample", &Use::ALL);
    let read = |logins: &[&Login]| Known::Read(logins.iter().copied().cloned().collect());
    let both = read(&[&ana, &ben]);
    assert!(both.same_as(&read(&[&ben, &ana])));
    assert!(!both.same_as(&read(&[&ana])) && !read(&[&ana]).same_as(&both));
    let mut out = ben.clone();
    out.taken_back = true;
    assert!(!both.same_as(&read(&[&out, &ana])));
    assert!(!read(&[]).same_as(&Known::Unread));
    assert!(Known::Unread.same_as(&Known::Unread));
}
