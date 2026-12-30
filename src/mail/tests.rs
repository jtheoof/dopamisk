//! Mail of a made-up EVE. All the characters and words in it are made up.

use super::*;
use crate::contracts::tests::{eve, log_of, Answers};
use crate::eve_login::Login;
use serde_json::{json, Value};

const ANA: u64 = 90_000_001;
const BEN: u64 = 90_000_002;

/// Words and numbers that only a mail has: none may be in a log.
const SECRETS: [&str; 6] = [
    "Teapots",
    "Marmalade",
    "Kettle Club",
    "555001",
    "90000001",
    "90000002",
];

fn mail(id: u64, more: Value) -> Value {
    let mut mail = json!({
        "mail_id": id,
        "from": BEN,
        "subject": "Teapots",
        "timestamp": "2026-12-02T10:00:00Z",
        "is_read": false,
        "labels": [1],
        "recipients": [{"recipient_id": ANA, "recipient_type": "character"}],
    });
    let more = more.as_object().unwrap().clone();
    mail.as_object_mut().unwrap().extend(more);
    mail
}

fn logins(server: &str) -> Logins {
    Logins::made_up(server, &[Login::made_up(ANA, "Ana Prime", &[Use::Mail])])
}

fn of(what: &str) -> String {
    format!("/characters/{ANA}/mail{what}")
}

#[test]
fn what_eve_tells_of_mail() {
    let to_all = json!([
        {"recipient_id": 98_000_001, "recipient_type": "corporation"},
        {"recipient_id": 145_000_001, "recipient_type": "mailing_list"},
        {"recipient_id": 5, "recipient_type": "fleet"},
    ]);
    let all = json!([
        mail(555_001, json!({})),
        mail(555_002, json!({"recipients": to_all, "is_read": true})),
        // As little as ESI promises.
        {"mail_id": 555_003},
        {"subject": "Marmalade"},
    ]);
    let text = json!({"body": "Marmalade<br>and <b>more</b>", "subject": "Teapots"});
    let kettle = json!([{"mailing_list_id": 145_000_001, "name": "Kettle Club"}]);
    let answers = [
        (of(""), (200, all.to_string())),
        (of("/555001"), (200, text.to_string())),
        (of("/lists"), (200, kettle.to_string())),
    ];
    let (server, asked) = eve(answers.into());
    let logins = logins(&server);
    let told = ask(&logins, ANA).ok().unwrap();
    // One has no ID.
    assert_eq!(told.len(), 3);
    let [new, to_all, bare] = &told[..] else {
        panic!()
    };
    assert!(!new.is_read && new.from == BEN && new.subject == "Teapots");
    assert_eq!(new.time(), unix_time("2026-12-02T10:00:00Z"));
    let to: Vec<To> = to_all.recipients.iter().map(|r| r.is).collect();
    assert_eq!(to, [To::Corporation, To::MailingList, To::Unknown]);
    assert!(to_all.is_read && bare.time().is_none() && bare.recipients.is_empty());

    let said = text_of(&logins, 555_001);
    assert_eq!(said.as_deref(), Some("Marmalade<br>and <b>more</b>"));
    // Deleted in the game meanwhile.
    assert_eq!(text_of(&logins, 555_002), None);
    let lists = lists(&logins, ANA).ok().unwrap();
    assert_eq!(lists[0].name, "Kettle Club");

    // Nothing is ever changed in the game, and nothing stays.
    let asked = asked.lock().unwrap();
    assert!(asked.iter().all(|a| a.starts_with("GET ")), "{asked:?}");
    assert!(!logins.api().kept_paths().is_empty());
    forget_answers(&logins);
    assert!(logins.api().kept_paths().is_empty());
}

fn text_of(logins: &Logins, mail: u64) -> Option<String> {
    text(logins, ANA, mail).unwrap()
}

#[test]
fn a_login_without_the_permission_is_not_used() {
    let (server, asked) = eve(Answers::new());
    let old = Login::made_up(ANA, "Ana Prime", &[Use::Notifications]);
    let logins = Logins::made_up(&server, &[old]);
    let lacks = Some(Problem::Lacks(Use::Mail));
    assert!(ask(&logins, ANA).err() == lacks);
    assert!(text(&logins, ANA, 555_001).err() == lacks);
    assert!(lists(&logins, ANA).err() == lacks);
    assert!(asked.lock().unwrap().is_empty());
}

#[test]
#[ignore]
fn asks_that_go_wrong() {
    for (status, body) in [
        (200, "Teapots Marmalade"),
        (200, r#"[{"mail_id": "Teapots"}]"#),
        (200, r#"{"body": 555001}"#),
        (403, r#"{"error":"Teapots"}"#),
        (404, r#"{"error":"Teapots"}"#),
        (500, "Marmalade"),
    ] {
        let answer = (status, body.to_string());
        let paths = ["", "/lists", "/555001"].map(|p| (of(p), answer.clone()));
        let (server, _) = eve(paths.into());
        let logins = logins(&server);
        eprintln!("{:?}", ask(&logins, ANA).err());
        eprintln!("{:?}", lists(&logins, ANA).err());
        eprintln!("{:?}", text(&logins, ANA, 555_001).err());
    }
    eprintln!("All asked");
}

#[test]
fn nothing_of_a_mail_is_in_the_log() {
    let log = log_of("mail::tests::asks_that_go_wrong");
    assert!(log.contains("NoAnswer") && log.contains("Forbidden"));
    for secret in SECRETS {
        assert!(!log.contains(secret), "{secret} is in the log");
    }
}

/// ESI counts both together.
#[test]
fn mail_leaves_most_of_what_eve_allows_to_the_contacts() {
    let (mut budget, now) = (Budget::default(), Instant::now());
    let asked = (0..1000).filter(|_| budget.take(now)).count();
    assert_eq!(asked, 30);
    assert!(!budget.take(now + WINDOW - Duration::from_secs(1)));
    assert!(budget.take(now + WINDOW));
    // The headers alone never use it up.
    let mut budget = Budget::default();
    assert!((0..1000).all(|n| budget.take(now + EVERY * n)));
}
