use super::super::marshal::test_util::{dict, f, flag, i, ids, rgba, s, seq, setting, u};
use super::super::marshal::{canon, dump, dump_checked, load};
use super::*;

const PACK: &str = "<color=0xFF66CCFF>Tést One</color>";
const TWIN: &str = "&lt;color=0xFF66CCFF&gt;Tést One&lt;/color&gt;";

fn name() -> Node {
    raw_name()
}

fn filter_of(groups: &[i32], never: &[i32], always: &[i32]) -> Node {
    dict(vec![
        (s("filteredStates"), ids(never)),
        (s("groups"), ids(groups)),
        (s("alwaysShownStates"), ids(always)),
    ])
}

fn tab(fields: Vec<(Node, Node)>) -> Node {
    dict(fields)
}

/// An account with an overview pack: two windows, and things that Dopamisk
/// knows nothing of.
pub(in crate::eve_settings) fn account() -> Node {
    let tabs = dict(vec![
        (
            i(0),
            tab(vec![
                (name(), u("<b>  Tëst  </b>")),
                (s("color"), seq(vec![f(1.0), f(1.0), f(0.25)])),
                (s("overview"), u(PACK)),
                (s("bracket"), u(PACK)),
                (s("tabColumns"), seq(vec![s("NAME"), s("TYPE")])),
            ]),
        ),
        (
            i(1),
            tab(vec![
                (s("newer"), i(7)),
                (name(), s("<b>  Sample  </")),
                (s("color"), bare(0x01)),
                (s("overview"), s("DefaultPreset_1")),
                (s("bracket"), s(ALL_BRACKETS)),
            ]),
        ),
        (
            i(2),
            tab(vec![
                (name(), s("All")),
                (s("overview"), s("Everything")),
                (s("bracket"), s(ALL_BRACKETS)),
            ]),
        ),
    ]);
    let filters = dict(vec![
        (u(PACK), filter_of(&[25, 26], &[13], &[11])),
        (u(TWIN), filter_of(&[25], &[], &[])),
        (s("DefaultPreset_1"), filter_of(&[25, 26, 27], &[], &[])),
        (u("Everything"), filter_of(&[25, 9999], &[11, 77], &[])),
    ]);
    let colors = dict(vec![
        (seq(vec![flag(), i(48)]), rgba([1.0, 0.7, 0.0])),
        (seq(vec![s("background"), i(13)]), rgba([0.0, 0.0, 0.6])),
        (seq(vec![s("something"), i(13)]), i(3)),
    ]);
    let blinks = dict(vec![(seq(vec![flag(), i(13)]), bare(0x1F))]);
    let overview = dict(vec![
        (s("tabsettings_new"), setting(tabs)),
        (s(WINDOWS), setting(seq(vec![ids(&[0, 2]), ids(&[1])]))),
        (s(FILTERS), setting(filters)),
        (
            s(UNSAVED),
            setting(dict(vec![(u(PACK), filter_of(&[1], &[], &[]))])),
        ),
        (s("activeOverviewPreset"), setting(u(PACK))),
        (s("flagOrder2"), setting(ids(&[11, 13, 200, 48]))),
        (s("flagStates2"), setting(ids(&[13, 200]))),
        (s("backgroundOrder2"), setting(ids(&[13, 11]))),
        (s("backgroundStates2"), setting(ids(&[11, 13]))),
        (s("stateColors"), setting(colors)),
        (s("stateBlinks"), setting(blinks)),
        (s("useSmallText"), setting(i(0))),
        (s("shipLabels"), setting(seq(vec![s("x"), u("✓")]))),
    ]);
    let ui = dict(vec![
        (s("scanner_presetInUse"), setting(u(PACK))),
        (u(PACK), setting(bare(0x01))),
    ]);
    dict(vec![(s("ui"), ui), (s("overview"), overview)])
}

/// Change the setup, save it, write the file and read it again.
fn saved(change: impl FnOnce(&mut Setup)) -> (Node, Setup) {
    let mut root = account();
    let before = read(&root).unwrap();
    let mut after = before.clone();
    change(&mut after);
    save(&mut root, &before, &after).unwrap();
    let root = load(&dump_checked(&root, "test").unwrap()).unwrap();
    let now = read(&root).unwrap();
    assert!(after.is_saved(&now));
    (root, now)
}

/// A copy of the file without some of the overview's settings.
fn without(root: &Node, keys: &[&str]) -> Node {
    let mut root = root.clone();
    let Some(Node::Dict(items)) = root.get_mut(GROUP) else {
        panic!()
    };
    items.retain(|(k, _)| !keys.iter().any(|key| k.key_str() == Some(key)));
    root
}

fn names(setup: &Setup) -> Vec<Vec<&str>> {
    let mut all = Vec::new();
    for window in &setup.windows {
        all.push(window.iter().map(|t| t.name.as_str()).collect());
    }
    all
}

#[test]
fn reads_an_overview_pack() {
    let setup = read(&account()).unwrap();
    assert_eq!(
        names(&setup),
        [vec!["<b>  Tëst  </b>", "All"], vec!["<b>  Sample  </"]]
    );
    let [first, all] = &setup.windows[0][..] else {
        panic!()
    };
    assert_eq!(first.color, Some([1.0, 1.0, 0.25]));
    assert_eq!((&*first.filter, all.color), (PACK, None));
    assert_eq!(all.brackets.as_deref(), Some(ALL_BRACKETS));
    let filter = setup.filter(PACK).unwrap();
    assert_eq!(filter.groups, BTreeSet::from([25, 26]));
    let exceptions = BTreeMap::from([(11, Exception::Always), (13, Exception::Never)]);
    assert_eq!(filter.exceptions, exceptions);
    // The twin is another filter.
    assert_eq!(setup.filters.len(), 4);
    // A state nobody knows is there, by its number.
    let tags: Vec<_> = setup.tags.iter().map(|t| (t.state, t.on)).collect();
    assert_eq!(tags, [(11, false), (13, true), (200, true), (48, false)]);
    assert!(setup.tags[1].blinks && !setup.backgrounds[0].blinks);
    assert_eq!(setup.tags[3].color, [1.0, 0.7, 0.0]);
    assert_eq!(setup.backgrounds[0].color, [0.0, 0.0, 0.6]);
    assert!(read(&dict(vec![])).is_none());
}

#[test]
fn without_a_change_nothing_is_written() {
    let mut root = account();
    let setup = read(&root).unwrap();
    assert_eq!(setup.changes(&setup), 0);
    save(&mut root, &setup, &setup).unwrap();
    assert_eq!(root, account());
}

#[test]
fn a_shared_object_is_written_out_in_full() {
    // A filter's name once, and by reference in the tab: as EVE has it.
    let mut d = vec![b'~', 1, 0, 0, 0, 0x16, 2];
    d.extend([0x13 | 0x40, 2, b'h', b'i', 0x13, 1, b'a']);
    d.extend([0x1B, 1, 0x13, 1, b'b']);
    d.extend(1u32.to_le_bytes());
    let root = load(&d).unwrap();
    let again = dump(&root);
    assert_ne!(again, d);
    assert_eq!(load(&again).unwrap(), root);
    assert_eq!(canon(&root), canon(&load(&again).unwrap()));
    assert_eq!(dump(&load(&again).unwrap()), again);
}

#[test]
fn a_tab_is_changed_and_its_columns_stay() {
    let (root, now) = saved(|s| {
        let id = s.windows[0][0].id;
        let tab = s.tab_mut(id).unwrap();
        tab.name = relabel(&tab.name, "Travel");
        tab.color = Some([0.0, 0.5, 1.0]);
        tab.brackets = Some(ALL_BRACKETS.into());
    });
    let tab = &now.windows[0][0];
    assert_eq!(tab.name, "<b>  Travel  </");
    assert_eq!(tab.color, Some([0.0, 0.5, 1.0]));
    let tabs = |root: &Node| stored(root, TABS).unwrap().clone();
    let Node::Dict(tabs) = tabs(&root) else {
        panic!()
    };
    let columns = tabs[0].1.get("tabColumns").unwrap();
    assert_eq!(items(Some(columns)).len(), 2);
    // Everything else is as it was.
    assert_eq!(
        canon(&without(&root, &[TABS, WINDOWS])),
        canon(&without(&account(), &[TABS, WINDOWS]))
    );
}

#[test]
fn tabs_are_added_moved_and_removed() {
    let (root, now) = saved(|s| {
        let (first, combat) = (s.windows[0][0].id, s.windows[1][0].id);
        // The last tab of a window stays.
        assert!(!s.remove_tab(combat));
        assert!(!s.move_tab(combat, 0, None));
        let new = s.add_tab(1, "Rocks", "Everything").unwrap();
        assert!(s.move_tab(combat, 0, Some(first)));
        assert!(!s.move_tab(new, 1, Some(new)));
        assert!(s.remove_tab(first));
    });
    assert_eq!(names(&now), [vec!["<b>  Sample  </", "All"], vec!["Rocks"]]);
    // Without gaps, as EVE has them.
    let Some(Node::Dict(tabs)) = stored(&root, TABS) else {
        panic!()
    };
    let mut keys: Vec<_> = tabs.iter().filter_map(|(k, _)| int(k)).collect();
    keys.sort();
    assert_eq!(keys, [0, 1, 2]);
    // What nobody knows of went with its tab.
    let combat = tabs.iter().find(|(_, t)| t.get("newer").is_some()).unwrap();
    let combat = combat.1.get("bracket").and_then(Node::key_str);
    assert_eq!(combat, Some(ALL_BRACKETS));
}

#[test]
fn what_is_changed_is_counted() {
    let before = read(&account()).unwrap();
    let changes = |f: fn(&mut Setup)| {
        let mut after = before.clone();
        f(&mut after);
        after.changes(&before)
    };
    assert_eq!(changes(|s| s.windows[0][0].color = None), 1);
    assert_eq!(changes(|s| s.windows[0].swap(0, 1)), 1);
    assert_eq!(changes(|s| assert!(s.remove_tab(2))), 1);
    assert_eq!(
        changes(|s| assert!(s.add_tab(0, "x", "Everything").is_some())),
        1
    );
    // The filter, and the tab that uses it.
    let rename = |s: &mut Setup| s.rename_filter("Everything", "All").unwrap();
    assert_eq!(changes(rename), 2);
    assert_eq!(changes(|s| s.tags.swap(0, 1)), 1);
    assert_eq!(changes(|s| s.backgrounds[0].blinks = true), 1);
    assert_eq!(changes(|s| s.options[2] = true), 1);
}

#[test]
fn a_filter_is_renamed_wherever_it_is() {
    let to = "<color=0xFF66CCFF>Pals</color>";
    let (root, now) = saved(|s| s.rename_filter(PACK, to).unwrap());
    let first = &now.windows[0][0];
    assert_eq!((&*first.filter, first.brackets.as_deref()), (to, Some(to)));
    for (group, key) in [
        ("overview", "activeOverviewPreset"),
        ("ui", "scanner_presetInUse"),
    ] {
        let its = root.get(group).and_then(|g| g.get(key)).unwrap().value();
        assert_eq!(its.key_str(), Some(to), "{key}");
    }
    assert!(stored(&root, UNSAVED).unwrap().get(to).is_some());
    // The twin is left alone.
    assert!(now.filter(TWIN).is_some() && now.filter(PACK).is_none());
    let mut setup = now;
    assert!(setup.rename_filter(to, "Everything").is_err());
    assert!(setup.rename_filter(to, "<b> </b>").is_err());
    assert!(setup.rename_filter(to, to).is_ok());
}

#[test]
fn a_filters_colour_is_in_its_name() {
    let red = Some([1.0, 0.4, 0.4]);
    assert_eq!(recolor("Mine", red), "<color=0xFFFF6666>Mine</color>");
    assert_eq!(recolor("Mine", None), "Mine");
    assert_eq!(recolor(PACK, None), label(PACK));
    // How strong it was, and the other markup.
    let odd = "<b><color='0x8066CCFF'>Mine</color></b>";
    assert_eq!(recolor(odd, red), "<b><color=0x80FF6666>Mine</color></b>");
    assert_eq!(recolor(odd, None), "<b>Mine</b>");
    let to = recolor(PACK, red);
    let (_, now) = saved(|s| assert_eq!(s.color_filter(PACK, red), Ok(to.clone())));
    let first = &now.windows[0][0];
    assert_eq!((&first.filter, &first.brackets), (&to, &Some(to.clone())));
    assert_eq!(color_in(&to).map(|c| (c[1] * 10.0).round()), Some(4.0));
}

#[test]
fn filters_swap_names() {
    let (_, now) = saved(|s| {
        s.rename_filter(PACK, "Meanwhile").unwrap();
        s.rename_filter("Everything", PACK).unwrap();
        s.rename_filter("Meanwhile", "Everything").unwrap();
    });
    let before = read(&account()).unwrap();
    let groups = |of: &Setup, name: &str| of.filter(name).unwrap().groups.clone();
    assert_eq!(groups(&now, PACK), groups(&before, "Everything"));
    assert_eq!(groups(&now, "Everything"), groups(&before, PACK));
}

#[test]
fn doubles_are_told_apart() {
    let mut setup = read(&account()).unwrap();
    assert_eq!(setup.filter_labels()["Everything"], "Everything");
    setup
        .copy_filter("Everything", "<color=0xFFFF6666>Everything</color>")
        .unwrap();
    let labels = setup.filter_labels();
    assert_eq!(labels["Everything"], "Everything (no colour)");
    let twin = labels["<color=0xFFFF6666>Everything</color>"].as_str();
    assert_eq!(twin, "Everything (#FF6666)");
    drop(labels);
    let red = Some([1.0, 0.4, 0.4]);
    assert!(setup.color_filter("Everything", red).is_err());
}

#[test]
fn a_filter_is_copied_changed_and_removed() {
    let (root, now) = saved(|s| {
        s.copy_filter("Everything", "Mine").unwrap();
        let mine = s.filters.iter_mut().find(|f| f.name == "Mine").unwrap();
        mine.groups.insert(30);
        mine.exceptions.insert(77, Exception::Always);
        s.remove_filter(TWIN).unwrap();
        assert!(s.remove_filter(PACK).is_err());
        let pack = s.filters.iter_mut().find(|f| f.name == PACK).unwrap();
        pack.groups.remove(&25);
    });
    let mine = now.filter("Mine").unwrap();
    // A group and a state nobody knows are kept.
    assert_eq!(mine.groups, BTreeSet::from([25, 30, 9999]));
    assert_eq!(mine.exceptions[&77], Exception::Always);
    assert!(now.filter(TWIN).is_none());
    // What was left unsaved in the game would hide the change.
    assert!(stored(&root, UNSAVED).unwrap().get(PACK).is_none());
}

#[test]
fn looks_are_changed() {
    let (root, now) = saved(|s| {
        s.tags.swap(0, 3);
        s.tags[0].on = true;
        s.tags[1].color = [0.0, 0.63, 0.57];
        s.tags[1].blinks = false;
        s.backgrounds[1].blinks = true;
        // EVE has 0 for no in some files; the other two aren't there.
        assert_eq!(s.options, [true, false, false, false]);
        s.options = [false, false, false, true];
    });
    assert_eq!(now.options, [false, false, false, true]);
    assert!(stored(&root, "applyToOtherObjects").is_none());
    let order: Vec<_> = now.tags.iter().map(|t| t.state).collect();
    assert_eq!(order, [48, 13, 200, 11]);
    assert!(now.tags[0].on && now.backgrounds[1].blinks);
    // The other surface has its own, and what isn't one stays.
    assert_eq!(now.backgrounds[0].color, [0.0, 0.0, 0.6]);
    let Some(Node::Dict(colors)) = stored(&root, COLORS) else {
        panic!()
    };
    assert_eq!(colors.len(), 4);
}

#[test]
fn nothing_is_saved_over_what_the_game_wrote() {
    let mut root = account();
    let before = read(&root).unwrap();
    let mut game = before.clone();
    game.windows[0][0].color = None;
    save(&mut root, &before, &game).unwrap();
    let written = root.clone();
    let mut mine = before.clone();
    mine.windows[0].swap(0, 1);
    assert!(save(&mut root, &before, &mine).is_err());
    assert_eq!(root, written);
}

#[test]
fn names_as_eve_shows_them() {
    assert_eq!(label(PACK), "Tést One");
    assert_eq!(label("<b>  Sample  </"), "Sample");
    assert_eq!(label("a < b"), "a");
    assert_eq!(label(TWIN), PACK);
    assert_eq!(filter_label(PACK), "Tést One");
    assert_eq!(filter_label("DefaultPreset_639442"), "Mining");
    assert_eq!(filter_label("DefaultPreset_1"), "EVE's own filter 1");
    assert_eq!(color_in(PACK), Some([0.4, 0.8, 1.0]));
    assert_eq!(color_in(TWIN), None);
    assert_eq!(name_like(PACK, " Pals "), "<color=0xFF66CCFF>Pals</color>");
    assert_eq!(name_like("Mine", "a<b>"), "ab");
    assert_eq!(name_like("DefaultPreset_7", "Mine"), "Mine");
    assert_eq!(name_like(PACK, "<>"), "");
    assert_eq!(color_in("<color=red>x</color>"), None);
}

#[test]
fn a_tabs_name_keeps_its_markup_and_its_length() {
    assert_eq!(relabel("Old", "Asteroid Belts And More"), "Asteroid Belts ");
    assert_eq!(relabel("<b>  Tëst  </b>", "Go"), "<b>  Go  </b>");
    assert_eq!(relabel("<b>  Tëst  </b>", "Everything"), "<b>Everything</");
    assert_eq!(relabel("Old", "a<b>c"), "abc");
    assert_eq!(label_room("<b>x</b>"), 12);
    assert_eq!(
        restyle("Sample", Style::Bold, true).as_deref(),
        Some("<b>Sample</b>")
    );
    assert_eq!(
        restyle("Everything", Style::Bold, true).as_deref(),
        Some("<b>Everything</")
    );
    assert_eq!(restyle("Thirteen char", Style::Bold, true), None);
    assert_eq!(
        restyle("<b>  Sample  </", Style::Bold, false).as_deref(),
        Some("  Sample  ")
    );
    assert_eq!(restyle("All", Style::Bold, false).as_deref(), Some("All"));
}

#[test]
fn styles_go_together() {
    let both = restyle("<b>Sample</b>", Style::Italic, true).unwrap();
    assert_eq!(both, "<i><b>Sample</b");
    assert!(Style::Bold.is_in(&both) && Style::Italic.is_in(&both));
    assert_eq!(label(&both), "Sample");
    let back = restyle(&both, Style::Bold, false).unwrap();
    assert_eq!(back, "<i>Sample</i>");
    assert_eq!(restyle(&back, Style::Italic, false).unwrap(), "Sample");
    let all = restyle(&both, Style::Underlined, true).unwrap();
    assert_eq!(
        (all.as_str(), label(&all).as_str()),
        ("<u><i><b>Sample", "Sample")
    );
    assert_eq!(restyle("<i><b>Targets", Style::Underlined, true), None);
    assert_eq!(relabel(&all, "Mine"), "<u><i><b>Mine");
}

/// On copies of real files, none of which is ever committed:
///
/// ```sh
/// EVE_PARITY_DIRS=<a copy>:<another> cargo test real_overviews -- --ignored --nocapture
/// ```
#[test]
#[ignore]
fn real_overviews() {
    let dirs = std::env::var("EVE_PARITY_DIRS").expect("set EVE_PARITY_DIRS");
    let files = std::env::split_paths(&dirs).flat_map(|d| std::fs::read_dir(d).unwrap());
    let files = files.map(|e| e.unwrap().path());
    let (mut all, mut some) = (0, 0);
    for file in files.filter(|p| p.extension().is_some_and(|e| e == "dat")) {
        let root = load(&std::fs::read(&file).unwrap()).unwrap();
        assert!(load(&dump(&root)).unwrap() == root);
        all += 1;
        let Some(before) = read(&root) else { continue };
        some += 1;
        let mut same = root.clone();
        save(&mut same, &before, &before).unwrap();
        assert!(same == root);
        // Change something of each, then change it back.
        let mut after = before.clone();
        let first = after.windows[0][0].id;
        after.move_tab(first, 0, None);
        after.add_tab(0, "New", &before.windows[0][0].filter);
        let filter = before.windows[0][0].filter.clone();
        after.rename_filter(&filter, "Renamed").unwrap();
        after.tags.reverse();
        after.backgrounds[0].color = [0.1, 0.2, 0.3];
        let mut changed = root.clone();
        save(&mut changed, &before, &after).unwrap();
        let there = read(&load(&dump(&changed)).unwrap()).unwrap();
        assert!(after.is_saved(&there));
        let mut back = there.clone();
        let new = back.windows[0].last().unwrap().id;
        assert!(back.remove_tab(new));
        back.move_tab(first, 0, back.windows[0].first().map(|t| t.id));
        back.rename_filter("Renamed", &filter).unwrap();
        back.tags.reverse();
        back.backgrounds[0].color = before.backgrounds[0].color;
        save(&mut changed, &there, &back).unwrap();
        assert!(before.is_saved(&read(&changed).unwrap()));
    }
    println!("{all} files, {some} with an overview");
    assert!(some > 0);
}

/// Another account, with an overview and a setting of its own.
fn another() -> Node {
    let tabs = dict(vec![(
        i(0),
        tab(vec![(name(), s("Own")), (s("overview"), s("Everything"))]),
    )]);
    let overview = dict(vec![
        (s("tabsettings_new"), setting(tabs)),
        (s("overviewColumns"), setting(seq(vec![s("NAME")]))),
    ]);
    let ui = dict(vec![
        (s("cameraOffset"), setting(i(7))),
        (s("overviewWidth"), setting(i(3))),
    ]);
    dict(vec![(s("ui"), ui), (s("overview"), overview)])
}

fn whole(root: Node) -> import::Whole {
    import::Whole::of(root).unwrap()
}

#[test]
fn an_overview_is_imported_whole_with_changes_on_top() {
    let from = whole(account());
    let mut root = another();
    let mut now = from.setup.clone();
    now.tab_mut(1).unwrap().name = "Changed".into();
    now.remove_tab(2);
    from.save(&mut root, &now).unwrap();
    let root = load(&dump_checked(&root, "test").unwrap()).unwrap();
    assert!(now.is_saved(&read(&root).unwrap()));
    // What isn't shown comes too, and nothing is left of the one before.
    let its = |of: &Node, key: &str| stored(of, key).map(canon);
    assert_eq!(its(&root, "shipLabels"), its(&account(), "shipLabels"));
    assert!(its(&root, "overviewColumns").is_none());
    let columns = |of: &Node| canon(stored(of, TABS).unwrap()).to_owned();
    assert_ne!(columns(&root), columns(&account()));
    let ui = root.get("ui").unwrap();
    assert_eq!(ui.get("cameraOffset").unwrap().value().number(), Some(7.0));
    // It's a setting of the overview's, and the other has none.
    assert!(ui.get("overviewWidth").is_none());
}

#[test]
fn the_same_overview_is_known_as_such() {
    let (from, other) = (whole(account()), whole(another()));
    assert!(!from.is_in(&other) && !other.is_in(&from));
    let mut root = another();
    from.save(&mut root, &from.setup).unwrap();
    assert!(from.is_in(&whole(root.clone())));
    // Not once anything is another, shown here or not.
    *value_mut(&mut root, "shipLabels", bare(0x01)).unwrap() = i(1);
    assert!(!from.is_in(&whole(root)));
}

/// The game removes a tab, or Dopamisk: the others keep their IDs here, and
/// get others when the file is read again.
#[test]
fn it_is_saved_again_after_a_tab_is_gone() {
    let mut root = account();
    let first = read(&root).unwrap();
    let mut shown = first.clone();
    assert!(shown.remove_tab(first.windows[0][0].id));
    save(&mut root, &first, &shown).unwrap();
    // As the page does.
    let mut file = read(&root).unwrap();
    rebase::keep_ids(&shown, &first, &mut file);
    let mut next = file.clone();
    next.windows[0][0].name = "Again".into();
    save(&mut root, &file, &next).unwrap();
    assert_eq!(read(&root).unwrap().windows[0][0].name, "Again");
    // But not over another overview.
    next.options[2] = !next.options[2];
    assert!(save(&mut root, &file, &next).is_err());
}

#[test]
fn a_colour_that_isnt_a_number_is_none() {
    for odd in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(color(&seq(vec![f(0.5), f(odd), f(0.5)])), None);
    }
    assert!(color(&seq(vec![f(0.5), f(2.0), f(0.5)])).is_some());
}

#[test]
fn a_name_hides_nothing_around_it() {
    assert_eq!(label("Ta\u{202E}b\n\u{7}s"), "Tabs");
}
