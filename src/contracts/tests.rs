//! Contracts of a made-up EVE. All the characters and words in them are
//! made up.

use super::*;
use crate::eve_login::Login;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

const ANA: u64 = 90_000_001;

/// Words and numbers that only a contract has: none may be in a log.
const SECRETS: [&str; 5] = ["Teapots", "4321", "777001", "90000001", "90000002"];

/// By path: the status and the body.
pub type Answers = HashMap<String, (u16, String)>;

/// An EVE that answers so, and what it was asked: the method, the path and
/// the body.
pub fn eve(answers: Answers) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = BufReader::new(stream.unwrap());
            let (mut first, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                stream.read_line(&mut line).unwrap();
                let line = line.trim();
                if line.is_empty() {
                    break;
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length: ") {
                    length = n.parse().unwrap();
                }
                if first.is_empty() {
                    first = line.to_string();
                }
            }
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            let body = String::from_utf8(body).unwrap();
            let mut parts = first.split(' ');
            let (method, path) = (parts.next().unwrap(), parts.next().unwrap());
            log.lock().unwrap().push(format!("{method} {path} {body}"));
            let nothing = (404, r#"{"error":"Teapots"}"#.to_string());
            let (status, body) = answers.get(path).unwrap_or(&nothing);
            let answer = format!(
                "HTTP/1.1 {status} So\r\nCache-Control: max-age=60\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.get_mut().write_all(answer.as_bytes());
        }
    });
    (server, asked)
}

/// As ESI has it. `more` goes over it.
pub fn contract(id: u64, kind: &str, status: &str, more: Value) -> Value {
    let mut contract = json!({
        "contract_id": id,
        "type": kind,
        "status": status,
        "title": "Teapots",
        "issuer_id": ANA,
        "issuer_corporation_id": 98_000_001,
        "for_corporation": false,
        "assignee_id": 90_000_002,
        "acceptor_id": 0,
        "availability": "personal",
        "date_issued": "2026-12-01T10:00:00Z",
        "date_expired": "2026-12-15T10:00:00Z",
        "price": 4321.5,
    });
    let more = more.as_object().unwrap().clone();
    contract.as_object_mut().unwrap().extend(more);
    contract
}

fn logins(server: &str) -> Logins {
    Logins::made_up(
        server,
        &[Login::made_up(ANA, "Ana Prime", &[Use::Contracts])],
    )
}

fn path() -> String {
    format!("/characters/{ANA}/contracts?page=1")
}

#[test]
fn what_eve_tells_of_contracts() {
    let done = json!({
        "acceptor_id": 90_000_002,
        "date_accepted": "2026-12-02T10:00:00Z",
        "date_completed": "2026-12-02T10:00:01Z",
    });
    let all = json!([
        contract(777_001, "item_exchange", "finished", done),
        contract(777_002, "courier", "in_progress", json!({"reward": 5.0})),
        // Of kinds that are newer than this.
        contract(777_003, "raffle", "paused", json!({"title": null})),
        contract(777_004, "raffle", "paused", json!({})),
        {"contract_id": 777_005},
    ]);
    let (server, asked) = eve([(path(), (200, all.to_string()))].into());
    let logins = logins(&server);
    let told = ask(&logins, ANA).ok().unwrap();
    // One lacks all but its ID.
    assert_eq!(told.len(), 4);
    let [done, courier, odd, _] = &told[..] else {
        panic!()
    };
    assert!(done.kind == Kind::ItemExchange && done.status == Status::Finished);
    assert_eq!(done.completed().unwrap() - done.accepted().unwrap(), 1);
    assert_eq!(
        done.expires().unwrap() - done.issued().unwrap(),
        14 * 86_400
    );
    assert_eq!((done.price, done.reward), (Some(4321.5), None));
    assert!(courier.accepted().is_none() && courier.reward == Some(5.));
    assert!(odd.kind == Kind::Unknown && odd.status == Status::Unknown);

    // ESI's answer counts for a while, but it's not kept once it's forgotten.
    assert!(ask(&logins, ANA).is_ok());
    assert_eq!(asked.lock().unwrap().len(), 1);
    forget_answers(&logins);
    assert!(logins.api().kept_paths().is_empty());
}

#[test]
fn a_login_without_the_permission_is_not_used() {
    let (server, asked) = eve(Answers::new());
    let old = Login::made_up(ANA, "Ana Prime", &[Use::Notifications]);
    let logins = Logins::made_up(&server, &[old]);
    assert!(ask(&logins, ANA).err() == Some(Problem::Lacks(Use::Contracts)));
    assert!(asked.lock().unwrap().is_empty());
}

/// What a test like this one, run by itself, writes in the log.
pub fn log_of(test: &str) -> String {
    let this = std::env::current_exe().unwrap();
    let run = std::process::Command::new(this)
        .args([test, "--exact", "--ignored", "--nocapture"])
        .output()
        .unwrap();
    assert!(run.status.success());
    let log = String::from_utf8([run.stdout, run.stderr].concat()).unwrap();
    assert!(log.contains("All asked"), "{log}");
    log
}

#[test]
#[ignore]
fn asks_that_go_wrong() {
    let odd = contract(777_001, "courier", "finished", json!({"price": "Teapots"}));
    for (status, body) in [
        (200, json!([odd]).to_string()),
        (200, "Teapots 4321".into()),
        (403, r#"{"error":"Teapots"}"#.into()),
        (404, r#"{"error":"Teapots"}"#.into()),
        (500, "Teapots".into()),
    ] {
        let inside = format!("/characters/{ANA}/contracts/777001/items");
        let answer = (status, body);
        let (server, _) = eve([(path(), answer.clone()), (inside, answer)].into());
        let logins = logins(&server);
        eprintln!("{:?}", ask(&logins, ANA).err());
        eprintln!("{:?}", items(&logins, ANA, 777_001).err());
        forget_answers(&logins);
        assert!(logins.api().kept_paths().is_empty());
    }
    eprintln!("All asked");
}

#[test]
fn nothing_of_a_contract_is_in_the_log() {
    let log = log_of("contracts::tests::asks_that_go_wrong");
    assert!(log.contains("NoAnswer") && log.contains("Forbidden"));
    for secret in SECRETS {
        assert!(!log.contains(secret), "{secret} is in the log");
    }
}
