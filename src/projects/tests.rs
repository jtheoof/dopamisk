//! Projects of a made-up EVE. All the corporations, characters and words in
//! them are made up.

use super::load::*;
use super::*;
use crate::eve_login::{Login, Logins, Use};
use serde_json::{json, Value};
use std::io::{Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ANA: u64 = 90_000_001;
const BEN: u64 = 90_000_002;
/// Example Corp and Sample Holdings.
const EXAMPLE: u64 = 98_000_001;
const SAMPLE: u64 = 98_000_002;
const FORT: u64 = 1_000_000_000_777;
const HED_GP: u32 = 30_001_161;
/// HED-GP is in it.
const REACH: u32 = 20_000_169;
const NAMES: [(u64, &str, &str); 4] = [
    (EXAMPLE, "corporation", "Example Corp"),
    (SAMPLE, "corporation", "Sample Holdings"),
    (REACH as u64, "constellation", "Example Reach"),
    (99_000_001, "alliance", "Paperclip Alliance"),
];

/// Words that only a project has: none may be in a log.
const SECRETS: [&str; 12] = [
    "Paperclip",
    "Example Reach",
    "Example Corp",
    "Teapots",
    "Marmalade",
    "Lighthouse",
    "aaaaaaaa",
    "777",
    "4321",
    "98000001",
    "90000001",
    "30001161",
];

fn project(n: usize, state: &str, modified: usize) -> Value {
    json!({
        "id": format!("aaaaaaaa-0000-4000-8000-{n:012}"),
        "name": format!("Teapots {n}"),
        "state": state,
        "last_modified": format!("2026-12-01T00:00:{modified:02}Z"),
        "progress": {"current": 4321, "desired": 9000},
        "reward": {"initial": 4321000.5, "remaining": 4321.25},
    })
}

/// What it does, and what it was asked: the path, and as whom.
struct Eve {
    /// By corporation, the last to change last.
    projects: Vec<(u64, Value)>,
    is_in: Vec<(u64, u64)>,
    /// So many to a page.
    page: usize,
    /// What a path that has this in it is answered with.
    broken: Option<(&'static str, u16, &'static str)>,
    asked: Vec<(String, String)>,
}

impl Eve {
    fn answer(&mut self, path: &str, who: &str, body: &str) -> (u16, String) {
        self.asked.push((path.into(), who.into()));
        if let Some((_, status, body)) = self.broken.filter(|(part, ..)| path.contains(part)) {
            return (status, body.into());
        }
        if path == "/v2/oauth/revoke" {
            return (200, String::new());
        }
        if path == "/characters/affiliation" {
            let asked: Vec<u64> = serde_json::from_str(body).unwrap();
            let is_in = self.is_in.iter().filter(|(c, _)| asked.contains(c));
            let is_in = is_in.map(|(c, id)| json!({"character_id": c, "corporation_id": id}));
            return (200, Value::from_iter(is_in).to_string());
        }
        if path.starts_with("/universe/structures/") {
            let fort = json!({"name": "HED-GP - Lighthouse", "solar_system_id": HED_GP});
            return (200, fort.to_string());
        }
        if path == "/universe/names" {
            let asked: Vec<u64> = serde_json::from_str(body).unwrap();
            let named = asked.iter().filter_map(|id| {
                let (_, category, name) = NAMES.iter().find(|(of, ..)| of == id)?;
                Some(json!({"id": id, "category": category, "name": name}))
            });
            return (200, Value::from_iter(named).to_string());
        }
        let (way, query) = path.split_once('?').unwrap_or((path, ""));
        let parts: Vec<&str> = way.trim_start_matches('/').split('/').collect();
        let corporation: u64 = parts[1].parse().unwrap();
        let member = |(c, id): &(u64, u64)| *id == corporation && who == format!("access{c}");
        if !self.is_in.iter().any(member) {
            return (403, r#"{"error":"Teapots are not for you"}"#.into());
        }
        let of_it = self.projects.iter().filter(|(id, _)| *id == corporation);
        let projects: Vec<Value> = of_it.map(|(_, p)| p.clone()).collect();
        match parts[3..] {
            [] => {
                let cursor = |way: &str| {
                    let value = query.split('&').find_map(|q| q.strip_prefix(way))?;
                    // "=" and "/" are in it.
                    value.strip_prefix("a%3D%2F")?.parse::<usize>().ok()
                };
                let end = cursor("before=").unwrap_or(projects.len());
                let start = match cursor("after=") {
                    Some(after) => after,
                    None => end.saturating_sub(self.page),
                };
                let page = json!({
                    "projects": projects[start..end],
                    "cursor": {"before": format!("a=/{start}"), "after": format!("a=/{end}")},
                });
                (200, page.to_string())
            }
            [id] => match projects.iter().find(|p| p["id"] == id) {
                Some(project) => {
                    let mut project = project.clone();
                    project["creator"] = json!({"id": BEN, "name": "Ben Sample"});
                    project["contribution"] = json!({
                        "reward_per_contribution": 4321.5,
                        "participation_limit": 4322,
                    });
                    project["details"] = json!({
                        "career": "Industrialist",
                        "created": "2026-12-01T00:00:00Z",
                        "description": "Marmalade <b>for</b><br><a href=\"showinfo:5\">everyone</a> <3",
                    });
                    project["configuration"] = json!({"deliver_item": {
                        "docking_locations": [
                            {"structure_id": project["fort"].as_u64().unwrap_or(FORT)},
                            {"moon_base_id": 5},
                            {"constellation_id": REACH},
                        ],
                        "items": [{"type_id": 34}, {"group_id": 1136}, {"mood_id": 3}],
                        "identities": [{"alliance_id": 99_000_001}],
                        "signatures": [{"signature_type_id": 4321}],
                    }});
                    (200, project.to_string())
                }
                None => (404, r#"{"error":"No Teapots"}"#.into()),
            },
            [_, "contribution", _] => (200, r#"{"contributed":4321}"#.into()),
            _ => (404, "{}".into()),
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
            let length = l.to_lowercase();
            length.strip_prefix("content-length: ")?.parse().ok()
        });
        if body.len() >= length.unwrap_or(0) {
            break (head.to_string(), body.to_string());
        }
    };
    let path = head.split(' ').nth(1)?;
    let who = head
        .lines()
        .find_map(|l| l.strip_prefix("authorization: Bearer "));
    let (status, body) = (eve.lock().unwrap()).answer(path, who.unwrap_or_default(), &body);
    let answer = format!(
        "HTTP/1.1 {status} So\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(answer.as_bytes()).ok()
}

struct World {
    eve: Arc<Mutex<Eve>>,
    logins: Logins,
    projects: Projects,
    now: Instant,
    /// The same in Unix time.
    time: i64,
}

/// Ana is in Example Corp, and so is Ben.
fn world(count: usize) -> World {
    let eve = Arc::new(Mutex::new(Eve {
        projects: (0..count)
            .map(|n| (EXAMPLE, project(n, "Active", 0)))
            .collect(),
        is_in: vec![(ANA, EXAMPLE), (BEN, EXAMPLE)],
        page: 100,
        broken: None,
        asked: Vec::new(),
    }));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let shared = eve.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            serve(stream, &shared);
        }
    });
    let uses = [Use::Projects, Use::Structures];
    let logins = [(ANA, "Ana Prime"), (BEN, "Ben Sample")];
    let logins = logins.map(|(id, name)| Login::made_up(id, name, &uses));
    World {
        eve,
        logins: Logins::made_up(&server, &logins),
        projects: Projects::default(),
        now: Instant::now(),
        time: 1_800_000_000,
    }
}

impl World {
    fn refresh(&mut self) -> Vec<Trouble> {
        let eve = Esi(&self.logins);
        self.projects.refresh_at(&eve, self.now, self.time)
    }

    /// So many seconds later. What ESI said has no time it counts for here,
    /// and who's in which corporation counts for an hour.
    fn later(&mut self, seconds: u64) -> Vec<Trouble> {
        self.now += Duration::from_secs(seconds);
        self.time += seconds as i64;
        self.refresh()
    }

    /// How often a path that ends so was asked for since the last time.
    fn asked(&self, end: &str) -> usize {
        let eve = self.eve.lock().unwrap();
        eve.asked.iter().filter(|(p, _)| p.ends_with(end)).count()
    }

    fn all(&self) -> Vec<Project> {
        let all = self.projects.all();
        all.flat_map(|(_, projects)| projects.cloned()).collect()
    }
}

#[test]
fn what_eve_tells_of_a_project() {
    let mut world = world(2);
    assert_eq!(world.refresh(), []);
    let all = world.all();
    assert!(all.len() == 2);
    let one = &all[0];
    assert!(one.listed.name == "Teapots 0" && one.listed.state == State::Active);
    assert!(one.given == BTreeMap::from([(ANA, 4321), (BEN, 4321)]));
    let details = one.details.as_ref().unwrap();
    assert!(details.kind() == Some("deliver_item"));
    assert!(details.contribution.reward_per_contribution == Some(4321.5));
    let places: Vec<Place> = details.places().collect();
    let names: Vec<_> = places.iter().map(|p| world.projects.place(*p)).collect();
    // The other is of a kind that isn't known here.
    assert!(names == [Some("HED-GP - Lighthouse"), None, Some("Example Reach")]);
    assert!(world.projects.place(Place::System(HED_GP)) == Some("HED-GP"));
}

#[test]
fn a_project_in_the_words_of_the_game() {
    let mut world = world(1);
    world.refresh();
    let mut shown = world.projects.shown();
    assert!(shown.len() == 1);
    let of = &mut shown[0];
    assert!(of.name.as_deref() == Some("Example Corp"));
    assert!(of.members == [ANA, BEN]);
    let one = &of.projects[0];
    assert!(one.kind.unwrap().name == "Deliver Item");
    assert!(one.career == Some(words::Career::Industrialist));
    assert!(one.description == "Marmalade for\neveryone <3");
    let says = |label: &str| one.facts.iter().find(|f| f.label == label).unwrap();
    assert!(says("Item").says == "Tritanium, Fuel Block and 1 more");
    assert!(says("Target").says == "Paperclip Alliance");
    // Nothing is said of what EVE has no name for.
    let labels: Vec<_> = one.facts.iter().map(|f| f.label).collect();
    assert!(labels == ["Item", "Target"], "{labels:?}");
    let [fort, moon, reach] = &one.spots[..] else {
        panic!("three places");
    };
    assert!(fort.systems.len() == 1 && fort.goal == Some(FORT));
    assert!(moon.name.is_none() && moon.systems.is_empty() && moon.goal.is_none());
    // No route leads to a whole constellation.
    assert!(reach.systems.len() > 1 && reach.goal.is_none());
    assert!(reach.systems.contains(&fort.systems[0]));
    // One more unit to the limit, and it's paid what's left at most.
    assert!(one.can_earn(ANA) == Some(4321.25));
    assert!(!one.is_at_limit(ANA) && one.is_active() && !one.is_completed());
    // A structure that only one may see goes with them.
    let by = fort.seen_by.unwrap();
    let other = if by == ANA { BEN } else { ANA };
    assert!(of.keep_only(&[other]));
    assert!(of.projects[0].spots[0].name.is_none());
    assert!(of.projects[0].given.keys().eq([&other]));
    assert!(!of.keep_only(&[]));
}

#[test]
fn a_project_says_what_it_pays() {
    let mut world = world(1);
    world.refresh();
    let one = world.projects.shown().remove(0).projects.remove(0);
    let with = |limit, multiplier, remaining, given| {
        let mut one = one.clone();
        one.terms.participation_limit = limit;
        one.terms.reward_per_contribution = Some(10.);
        one.terms.submission_multiplier = multiplier;
        one.progress = Progress {
            current: 100,
            desired: 200,
        };
        one.reward = Some(Reward {
            initial: 1e9,
            remaining,
        });
        one.given = BTreeMap::from([(ANA, given)]);
        one
    };
    let earns = |one: words::One| one.can_earn(ANA).unwrap();
    assert!(earns(with(None, None, 1e6, 0)) == 1000.);
    assert!(earns(with(Some(30), None, 1e6, 10)) == 200.);
    assert!(earns(with(Some(30), None, 50., 10)) == 50.);
    assert!(earns(with(None, Some(2.), 1e6, 0)) == 500.);
    let full = with(Some(30), None, 1e6, 30);
    assert!(full.is_at_limit(ANA) && !full.is_active());
    assert!(earns(full) == 0.);
    let mut done = with(None, None, 1e6, 5);
    done.progress.current = 200;
    assert!(done.is_completed() && !done.is_active() && done.can_earn(ANA) == Some(0.));
    let mut free = with(None, None, 1e6, 0);
    free.reward = None;
    assert!(free.can_earn(ANA).is_none());
}

#[test]
fn only_what_changed_is_asked_again() {
    let mut world = world(2);
    world.refresh();
    // EVE may have said what was so a minute before.
    world.later(60);
    let before = world.asked("");
    world.later(60);
    // The list and the end of it.
    assert_eq!(world.asked("") - before, 2);
    world.eve.lock().unwrap().projects[1].1 = project(1, "Active", 5);
    let before = world.asked("");
    world.later(60);
    assert_eq!(world.asked("") - before, 2 + 3);
    // One that ended is gone.
    world.eve.lock().unwrap().projects.pop();
    world.later(60);
    assert!(world.all().len() == 1);
}

#[test]
fn a_long_list_comes_in_parts() {
    let mut world = world(25);
    world.eve.lock().unwrap().page = 10;
    assert_eq!(world.refresh(), []);
    let names: Vec<String> = world.all().into_iter().map(|p| p.listed.name).collect();
    let right: Vec<String> = (0..25).map(|n| format!("Teapots {n}")).collect();
    assert!(names == right, "each of them once, in EVE's order");
}

#[test]
fn eve_is_not_asked_for_more_than_it_allows() {
    let mut world = world(300);
    let asked = |world: &World| {
        let eve = world.eve.lock().unwrap();
        let by = |who: &str| eve.asked.iter().filter(|(_, w)| w == who).count();
        (by(&format!("access{ANA}")), by(&format!("access{BEN}")))
    };
    for _ in 0..15 {
        world.later(59);
    }
    let (ana, ben) = asked(&world);
    // Two each, and the lists go on. A structure's name counts elsewhere.
    assert!((170..=228).contains(&ana), "{ana}");
    assert!((170..=228).contains(&ben), "{ben}");
    let lists = |world: &World| {
        let eve = world.eve.lock().unwrap();
        eve.asked
            .iter()
            .filter(|(p, _)| p.contains("state="))
            .count()
    };
    let before = lists(&world);
    assert_eq!(world.later(1), []);
    assert!(lists(&world) > before);
    // The rest comes once there's room again.
    for _ in 0..110 {
        world.later(60);
    }
    assert!(world.all().iter().all(|p| p.given.len() == 2));
}

#[test]
fn when_nobody_may_be_asked_it_does_not_say_that_there_are_none() {
    // A list that takes many pages.
    let mut world = world(19);
    world.eve.lock().unwrap().page = 1;
    let no_answer = Trouble {
        step: Step::List,
        why: Problem::NoAnswer,
    };
    let all = (0..30).map(|_| world.later(1)).collect::<Vec<_>>();
    assert!(all[0].is_empty() && all[29].contains(&no_answer));
    assert!(world.all().len() == 19, "and what's known stays");
}

#[test]
fn what_eve_did_not_answer_costs_nothing() {
    let mut world = world(40);
    world.eve.lock().unwrap().broken = Some(("/contribution/", 502, ""));
    for _ in 0..8 {
        world.later(60);
        // It isn't asked again for a while after that: there's no time here.
        world.logins.api().forget(ANA);
        world.logins.api().forget(BEN);
    }
    assert!(world.all().iter().all(|p| p.given.is_empty()));
    world.eve.lock().unwrap().broken = None;
    assert_eq!(world.later(60), []);
    assert!(world.all().iter().all(|p| p.given.len() == 2));
}

#[test]
fn a_contribution_that_is_missing_costs_as_much_as_a_refusal() {
    let mut world = world(150);
    world.eve.lock().unwrap().broken = Some(("/contribution/", 404, "{}"));
    let missing = |world: &World| world.asked(&format!("/contribution/{ANA}"));
    assert_eq!(world.refresh(), []);
    // A few may be on their way when it's enough.
    assert!((30..50).contains(&missing(&world)), "{}", missing(&world));
    for _ in 0..13 {
        world.later(60);
    }
    let all = {
        let eve = world.eve.lock().unwrap();
        let who = format!("access{ANA}");
        eve.asked.iter().filter(|(_, w)| *w == who).count()
    };
    let cost = 5 * missing(&world) + 2 * (all - missing(&world));
    assert!(cost <= 600, "{cost}: that's all EVE allows");
    for _ in 0..60 {
        world.later(60);
    }
    let given = BTreeMap::from([(ANA, 0), (BEN, 0)]);
    assert!(world.all().iter().all(|p| p.given == given));
}

#[test]
fn a_list_that_eve_told_too_long_ago_goes() {
    let mut world = world(2);
    {
        let mut eve = world.eve.lock().unwrap();
        eve.is_in[1].1 = SAMPLE;
        eve.projects[1].0 = SAMPLE;
    }
    world.refresh();
    let told = world.time;
    // Only one of the corporations is answered for.
    world.eve.lock().unwrap().broken = Some(("98000001/projects?", 502, ""));
    world.later(60);
    let old = |time: i64| time <= told;
    assert!(world.all().len() == 2);
    assert!(world.projects.drop_old(old));
    let shown = world.projects.shown();
    let left: Vec<_> = shown.iter().map(|c| (c.id, c.projects.len())).collect();
    assert_eq!(left, [(EXAMPLE, 0), (SAMPLE, 1)]);
    assert!(shown[0].told.is_none() && shown[1].told == Some(world.time));
    assert!(!world.projects.drop_old(old), "once");
    // Nothing of what they were about is left either.
    assert!(world.projects.drop_old(|_| true));
    assert!(world.projects.structure(FORT).is_none());
    assert!(world.projects.name(REACH.into()).is_none());
    assert!(world.projects.name(EXAMPLE).is_some());
}

#[test]
fn who_is_refused_once_is_not_asked_for_again() {
    let mut world = world(50);
    world.eve.lock().unwrap().broken = Some(("/contribution/", 403, "{}"));
    let troubles = world.refresh();
    assert!(troubles.iter().all(|t| t.why == Problem::Forbidden));
    assert_eq!(world.asked(&format!("/contribution/{ANA}")), 1);
    assert_eq!(world.asked(&format!("/contribution/{BEN}")), 1);
    // They may have left: what they could see is gone.
    assert!(world.all().is_empty());
    let kept = world.logins.api().kept_paths();
    assert!(
        !kept.iter().any(|p| p.contains("/projects")),
        "{}",
        kept.len()
    );
    assert!(world.projects.refused() == ["Example Corp"]);
    let before = world.asked("");
    world.later(60);
    assert_eq!(world.asked(""), before);
}

#[test]
fn structures_are_asked_about_a_few_at_a_time() {
    let mut world = world(90);
    for (n, (_, project)) in world.eve.lock().unwrap().projects.iter_mut().enumerate() {
        project["fort"] = json!(FORT + 1 + n as u64);
    }
    world.eve.lock().unwrap().broken = Some(("/structures/", 404, "{}"));
    let asked = |world: &World| {
        let eve = world.eve.lock().unwrap();
        let all = eve.asked.iter().map(|(p, who)| (p.clone(), who.clone()));
        let all: Vec<_> = all.filter(|(p, _)| p.contains("/structures/")).collect();
        let each: std::collections::HashSet<_> = all.iter().cloned().collect();
        assert_eq!(all.len(), each.len(), "nobody twice for the same");
        all.len()
    };
    world.refresh();
    // Eight are asked about at the same time.
    let first = asked(&world);
    assert!((20..=28).contains(&first), "{first}");
    world.later(60);
    let second = asked(&world) - first;
    assert!((20..=28).contains(&second), "{second}");
}

#[test]
fn what_only_one_who_left_could_see_goes() {
    let mut world = world(1);
    let of_ben = (SAMPLE, project(7, "Active", 0));
    {
        let mut eve = world.eve.lock().unwrap();
        eve.projects.push(of_ben);
        eve.is_in[1].1 = SAMPLE;
    }
    world.refresh();
    assert!(world.all().len() == 2);
    // Logged out here: at once, without asking EVE.
    world.projects.keep_only(&[ANA]);
    assert!(world.all().len() == 1);
    world.refresh();
    assert!(world.all().len() == 2);
    // Logged out while EVE answered, or in another Dopamisk.
    world.logins.log_out(BEN).unwrap();
    world.refresh();
    assert!(world.all().len() == 1);
    let kept = world.logins.api().kept_paths();
    assert!(!kept.iter().any(|p| p.contains(&SAMPLE.to_string())));
    // Left the corporation: EVE says so before it tells of the new one.
    world.eve.lock().unwrap().is_in[0].1 = SAMPLE;
    let forbidden = Trouble {
        step: Step::List,
        why: Problem::Forbidden,
    };
    assert_eq!(world.later(60), [forbidden]);
    assert!(world.all().is_empty());
    // It isn't asked in vain each minute.
    let before = world.asked("");
    world.later(60);
    assert_eq!(world.asked(""), before);
}

#[test]
fn nothing_is_left_once_it_is_forgotten() {
    let mut world = world(2);
    world.refresh();
    let kept = || world.logins.api().kept_paths();
    assert!(kept().iter().any(|p| p.contains("/projects/")));
    assert!(kept().iter().any(|p| p.starts_with("universe/structures/")));
    world.projects.forget();
    forget_answers(&world.logins);
    assert!(world.projects.is_empty() && world.projects.shown().is_empty());
    assert!(kept().is_empty(), "{}", kept().len());
}

#[test]
fn what_was_known_stays_when_eve_does_not_answer() {
    let mut world = world(1);
    world.refresh();
    world.eve.lock().unwrap().broken = Some(("state=", 502, "Teapots"));
    let trouble = Trouble {
        step: Step::List,
        why: Problem::NoAnswer,
    };
    assert_eq!(world.later(60), [trouble]);
    assert!(world.all().len() == 1);
}

#[test]
fn npc_corporations_and_logins_without_the_permission_are_left_out() {
    let mut world = world(1);
    world.eve.lock().unwrap().is_in[0].1 = 1_000_125;
    world.logins.log_out(BEN).unwrap();
    assert_eq!(world.refresh(), []);
    let asked = world.asked("") - world.asked("/revoke");
    assert_eq!(asked, 1, "only for the corporation");
    let old = Login::made_up(ANA, "Ana Prime", &[Use::Docked]);
    let logins = Logins::made_up("http://127.0.0.1:1", &[old]);
    assert!(Projects::default().refresh(&Esi(&logins)).is_empty());
}

const LOADS: &str = "projects::tests::loads_that_go_wrong";

/// For the test below, which reads what this one writes.
#[test]
#[ignore]
fn loads_that_go_wrong() {
    let garbled = r#"{"projects":"Teapots 4321","contributed":"Marmalade","name":777}"#;
    for part in [
        "nothing",
        "/affiliation",
        "state=",
        "-000000000001",
        "/contribution/",
        "/structures/",
        "/names",
    ] {
        for (status, body) in [
            (200, garbled),
            (200, "Teapots"),
            (400, garbled),
            (403, garbled),
            (404, garbled),
            (500, garbled),
        ] {
            let mut world = world(3);
            world.refresh();
            world.eve.lock().unwrap().broken = Some((part, status, body));
            for project in &mut world.eve.lock().unwrap().projects {
                project.1["last_modified"] = "2026-12-02T00:00:00Z".into();
            }
            for trouble in world.later(60) {
                eprintln!("{trouble:?} {}", trouble.why);
            }
            let fresh = &mut Projects::default();
            for trouble in fresh.refresh(&Esi(&world.logins)) {
                eprintln!("{trouble:?} {}", trouble.why);
            }
        }
    }
    eprintln!("All loaded");
}

/// Nobody else's business: see the module.
#[test]
fn nothing_of_a_project_is_in_the_log() {
    let this = std::env::current_exe().unwrap();
    let run = std::process::Command::new(this)
        .args([LOADS, "--exact", "--ignored", "--nocapture"])
        .output()
        .unwrap();
    assert!(run.status.success());
    let log = [run.stdout, run.stderr].concat();
    let log = String::from_utf8(log).unwrap();
    assert!(log.contains("All loaded") && log.contains("NoAnswer"));
    for secret in SECRETS {
        assert!(!log.contains(secret), "{secret} is in the log");
    }
}
