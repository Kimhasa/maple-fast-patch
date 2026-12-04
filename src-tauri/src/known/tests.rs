//! Tests of the list of known game files the app keeps: when a patch is added to it, when it
//! is left as it is and what the log says then, and which kept list is gone by. The patches
//! are made up, as the engine would have read them, and the lists are kept in folders that
//! are made for the tests.

use std::collections::{BTreeMap, BTreeSet};

use mfp_check::known::Expect;
use mfp_engine::plan::{Action, Entry, Layout};
use mfp_kms::{Client, Server};

use super::*;
use crate::harness::StandIns;
use crate::made::Registered;
use crate::scratch::Scratch;

/// A site of `client` that keeps its files in a folder of `scratch`.
fn site_of(client: &'static Client, scratch: &Scratch) -> Site {
    Site::of(client, scratch.0.join(client.server.key()), StandIns::default(), Registered::nowhere())
}

/// A made-up patch, as the engine reads one: the files it starts from, and its entries.
fn patch(originals: &[(&str, u32)], entries: Vec<Entry>) -> Plan {
    Plan {
        layout: Layout::Table,
        originals: originals.iter().map(|(name, crc)| ((*name).to_owned(), *crc)).collect(),
        entries,
        contents_len: 0,
        reach: BTreeMap::new(),
    }
}

fn creates(name: &str, crc: u32, len: u64) -> Entry {
    Entry { name: name.to_owned(), action: Action::Create { len, crc } }
}

fn rebuilds(name: &str, new_crc: u32, new_len: u64) -> Entry {
    let action = Action::Rebuild { old_crc: None, new_crc, new_len, sources: BTreeSet::new() };
    Entry { name: name.to_owned(), action }
}

/// The main patch of `client` from version `from` to `to`, as a check describes it.
fn main_patch(client: &Client, from: u32, to: u32) -> Target {
    Target {
        label: format!("Ver {}", client.version_label(to)),
        size: 1 << 30,
        url: client.patch_url(from, to),
        file_name: client.patch_file_name(from, to),
        version: to,
        minor: None,
    }
}

/// The minor patch of `client` from minor `from` to `to` of `version`, as a check describes it.
fn minor_patch(client: &Client, version: u32, from: u32, to: u32) -> Target {
    Target {
        label: format!("Ver {} 마이너버전({to})", client.version_label(version)),
        size: 1 << 20,
        url: client.minor_patch_url(version, from, to),
        file_name: client.minor_patch_file_name(version, from, to),
        version,
        minor: Some(to),
    }
}

/// The checksum the table the app was built with has for the game's program of `client` at
/// its newest state: a file every main patch starts from.
fn program_at_the_end(client: &Client) -> u32 {
    let built_in = Table::built_in(client.server);
    match built_in.at(client.game_program, built_in.states.len() - 1) {
        Some(Expect::File { crc, .. }) => crc,
        other => panic!("the table says of the game's program: {other:?}"),
    }
}

/// What a main patch of `client` does that follows the table the app was built with: it
/// starts from the game's program as the table has it, rebuilds it, and brings a new file.
fn next_main(client: &Client) -> Plan {
    patch(
        &[(client.game_program, program_at_the_end(client))],
        vec![rebuilds(client.game_program, 0x0422_0001, 4096), creates(r"Data\Made\Up_000.wz", 0xfeed, 77)],
    )
}

/// The names of what is in the data folder of `site`.
fn in_data(site: &Site) -> Vec<String> {
    let Ok(files) = std::fs::read_dir(&site.data) else { return Vec::new() };
    let mut names: Vec<String> = files.flatten().map(|file| file.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

#[test]
fn a_patch_that_follows_the_list_is_added_and_the_list_is_kept() {
    let scratch = Scratch::new("known-grows");
    for server in Server::ALL {
        let (client, site) = (server.client(), site_of(server.client(), &scratch));
        let built_in = Table::built_in(server);
        let ends = built_in.newest();
        let state = |version, minor| State { version, minor };
        // Nothing is kept before a patch that says something new.
        assert_eq!(kept(&site), None);

        // The main patch to the version after the newest the app was built with.
        let (next, main) = (ends.version + 1, next_main(client));
        let learning = learn(&site, Some(&main_patch(client, ends.version, next)), &main);
        assert_eq!(learning, Learning::Grown(state(next, 1)));
        assert_eq!(learning.line(), Some(format!("known files: the list now reaches {next}.1")));
        // It is written whole, under its one name, and nothing is left beside it.
        assert_eq!(in_data(&site), [KEPT]);
        let table = kept(&site).expect("the list that was just written");
        assert_eq!((table.server, table.newest()), (server, state(next, 1)));
        assert_eq!(table.states[..built_in.states.len()], built_in.states[..]);
        let at = table.states.len() - 1;
        assert_eq!(table.at(client.game_program, at), Some(Expect::File { crc: 0x0422_0001, len: Some(4096) }));
        assert_eq!(table.at(r"Data\Made\Up_000.wz", at), Some(Expect::File { crc: 0xfeed, len: Some(77) }));
        // What the app was built with is all still there: a folder at an older version is
        // told as before.
        assert_eq!(table.sheets()[..at], built_in.sheets()[..]);

        // The minor patches of that version follow: the next one, and one that leads
        // past the one after it.
        let step = patch(&[], vec![creates(r"Data\Made\Up_000.wz", 0xbeef, 78)]);
        let learning = learn(&site, Some(&minor_patch(client, next, 1, 2)), &step);
        assert_eq!(learning, Learning::Grown(state(next, 2)));
        let jump = patch(&[(r"Data\Made\Up_000.wz", 0xbeef)], vec![rebuilds(r"Data\Made\Up_000.wz", 0xcafe, 79)]);
        let learning = learn(&site, Some(&minor_patch(client, next, 2, 5)), &jump);
        assert_eq!(learning, Learning::Grown(state(next, 5)));
        assert_eq!(learning.line(), Some(format!("known files: the list now reaches {next}.5")));
        let table = kept(&site).unwrap();
        assert_eq!(table.states[built_in.states.len()..], [state(next, 1), state(next, 2), state(next, 5)]);

        // A patch the list reaches already adds nothing, and the log has no line of it:
        // the same patch again, and any patch of the versions the app was built with.
        let before = std::fs::read(kept_at(&site)).unwrap();
        for known in [minor_patch(client, next, 2, 5), main_patch(client, ends.version, next)] {
            let learning = learn(&site, Some(&known), &jump);
            assert_eq!((&learning, learning.line()), (&Learning::Reached, None));
        }
        assert_eq!(std::fs::read(kept_at(&site)).unwrap(), before);
        assert_eq!(in_data(&site), [KEPT]);

        // What is kept is what the patches said, and names nothing of this PC.
        let text = String::from_utf8(before).unwrap();
        assert!(text.starts_with(KEPT_BY) && text[KEPT_BY.len()..].starts_with(&format!("client {}\n", server.key())));
        let folder = scratch.0.to_string_lossy().to_lowercase();
        assert!(!text.to_lowercase().contains(&folder) && !text.contains(":\\"), "{server:?}");
    }
    // Each client has its own list, in its own folder.
    let (live, test) = (site_of(&mfp_kms::LIVE, &scratch), site_of(&mfp_kms::TEST, &scratch));
    assert_ne!(kept_at(&live), kept_at(&test));
    assert_eq!((kept(&live).unwrap().server, kept(&test).unwrap().server), (Server::Live, Server::Test));
}

#[test]
fn a_patch_that_does_not_follow_the_list_leaves_it_as_it_is_and_the_log_says_why() {
    let scratch = Scratch::new("known-stays");
    let (client, site) = (&mfp_kms::LIVE, site_of(&mfp_kms::LIVE, &scratch));
    let ends = Table::built_in(Server::Live).newest();
    let (version, minor) = (ends.version, ends.minor);
    let end = format!("{version}.{minor}");
    let whole = patch(&[], vec![creates(r"Data\Made\Up_000.wz", 0xfeed, 77)]);
    let other_program = patch(&[(client.game_program, !program_at_the_end(client))], whole.entries.clone());
    let unheard_of = patch(&[(r"Data\Made\Never.wz", 7)], whole.entries.clone());
    let not_added: [(&str, Option<Target>, &Plan, String); 7] = [
        (
            "a main patch from a version the list does not end at",
            Some(main_patch(client, version + 1, version + 2)),
            &whole,
            format!("the patch starts from {} (last minor), and the list ends at {end}", version + 1),
        ),
        (
            "a minor patch of the next version",
            Some(minor_patch(client, version + 1, 1, 2)),
            &whole,
            format!("the patch starts from {}.1, and the list ends at {end}", version + 1),
        ),
        (
            "a minor patch from a minor the list does not end at",
            Some(minor_patch(client, version, minor + 1, minor + 2)),
            &whole,
            format!("the patch starts from {version}.{}, and the list ends at {end}", minor + 1),
        ),
        (
            "a main patch that starts from another program than the list ends with",
            Some(main_patch(client, version, version + 1)),
            &other_program,
            format!("1 file(s) the patch starts from are not what the list has at {end}"),
        ),
        (
            "a main patch that names no file it starts from",
            Some(main_patch(client, version, version + 1)),
            &whole,
            "the patch names no file it starts from that the list knows".to_owned(),
        ),
        (
            "a main patch that starts from files the list has never heard of",
            Some(main_patch(client, version, version + 2)),
            &unheard_of,
            "the patch names no file it starts from that the list knows".to_owned(),
        ),
        (
            "a patch that is not one of the client's own",
            None,
            &whole,
            "it is not known where the patch leads".to_owned(),
        ),
    ];
    for (what, target, plan, why) in &not_added {
        let learning = learn(&site, target.as_ref(), plan);
        assert_eq!(learning, Learning::Not(why.clone()), "{what}");
        let line = learning.line().unwrap();
        assert_eq!(line, format!("known files: not added to. {why}"), "{what}");
        // The line names no folder and no file of this PC.
        assert!(!line.contains('\\') && !line.contains('/') && !line.contains(".wz"), "{what}: {line}");
        // Nothing was written, and no list is gone by but the one the app was built with.
        assert!(in_data(&site).is_empty() && kept(&site).is_none(), "{what}: {:?}", in_data(&site));
    }

    // With a list that has grown, a patch that does not follow it leaves that list as it is.
    let next = main_patch(client, version, version + 1);
    assert_eq!(
        learn(&site, Some(&next), &next_main(client)),
        Learning::Grown(State { version: version + 1, minor: 1 })
    );
    let before = std::fs::read(kept_at(&site)).unwrap();
    for (what, target, plan) in [
        ("a minor that is not the next", minor_patch(client, version + 1, 2, 3), &whole),
        ("a main patch of the version after", main_patch(client, version + 2, version + 3), &whole),
        ("a main patch from other files", main_patch(client, version + 1, version + 2), &other_program),
    ] {
        assert!(matches!(learn(&site, Some(&target), plan), Learning::Not(_)), "{what}");
        assert_eq!(std::fs::read(kept_at(&site)).unwrap(), before, "{what}");
    }
    assert_eq!(in_data(&site), [KEPT]);

    // A session against a made-up world keeps nothing of its patches: they are not Nexon's.
    let scratch = Scratch::new("known-made-up");
    let made_up = Site::of(client, scratch.0.join("data"), StandIns::of_a_session(), Registered::nowhere());
    let learning = learn(&made_up, Some(&next), &next_main(client));
    assert_eq!(learning, Learning::Not("the patch files are not from Nexon's server".to_owned()));
    assert!(in_data(&made_up).is_empty());
}

#[test]
fn a_kept_list_that_is_of_no_use_is_passed_over_and_goes_with_the_next_patch() {
    let scratch = Scratch::new("known-useless");
    let (client, site) = (&mfp_kms::LIVE, site_of(&mfp_kms::LIVE, &scratch));
    std::fs::create_dir_all(&site.data).unwrap();
    let built_in = Table::built_in(Server::Live);
    let ends = built_in.newest();
    let grown = {
        let mut table = built_in.clone();
        let step = Step::Main { from: ends.version, to: ends.version + 1 };
        table.learn(step, &Says::of(&next_main(client))).unwrap();
        table
    };
    // A list that has grown is gone by, with or without the two lines it begins with.
    std::fs::write(kept_at(&site), grown.text()).unwrap();
    assert_eq!(kept(&site), Some(grown.clone()));

    // The second state of it, written as one of a version long after the last.
    let second = built_in.states[1];
    let out_of_order = grown.text().replacen(
        &format!("state {} {}\n", second.version, second.minor),
        &format!("state {} {}\n", second.version + 50, second.minor),
        1,
    );
    let of_the_test_world = grown.text().replacen("client live\n", "client test\n", 1);
    let cut_off = &grown.text()[..grown.text().len() / 2];
    let useless: [(&str, String); 7] = [
        ("nothing", String::new()),
        ("no table", "the app did not write this".to_owned()),
        ("a table that ends in the middle of a line", format!("{}\t", cut_off.trim_end())),
        ("the other client's table", of_the_test_world),
        ("a table that reaches no further than the one the app was built with", built_in.text()),
        ("a table whose states are out of order", out_of_order),
        ("a table with a name that leaves the folder", format!("{}..\\..\\evil.dll\t0:0000000a\n", grown.text())),
    ];
    for (what, text) in &useless {
        std::fs::write(kept_at(&site), text).unwrap();
        assert_eq!(kept(&site), None, "{what}");
        // Reading it has changed nothing.
        assert_eq!(std::fs::read_to_string(kept_at(&site)).unwrap(), *text, "{what}");
    }
    // A file that is longer than any table is not read at all.
    let long = std::fs::File::create(kept_at(&site)).unwrap();
    long.set_len(KEPT_MOST + 1).unwrap();
    drop(long);
    assert_eq!(kept(&site), None);

    // The next patch that is applied takes such a file away: with nothing to add to the
    // list the app was built with, there is no list to keep.
    let known = main_patch(client, ends.version - 1, ends.version);
    assert_eq!(learn(&site, Some(&known), &next_main(client)), Learning::Reached);
    assert!(in_data(&site).is_empty(), "{:?}", in_data(&site));
    // And a patch that adds to it writes the list anew in the place of such a file, also
    // over what a write that was cut off left under the other name.
    std::fs::write(kept_at(&site), "the app did not write this").unwrap();
    std::fs::write(kept_at(&site).with_extension("new"), "client live\nstate 1 0\nhalf a ta").unwrap();
    let next = main_patch(client, ends.version, ends.version + 1);
    assert!(matches!(learn(&site, Some(&next), &next_main(client)), Learning::Grown(_)));
    assert_eq!(in_data(&site), [KEPT]);
    assert_eq!(kept(&site), Some(grown));
}

#[test]
fn which_patch_a_file_is_is_read_from_the_name_it_is_kept_under() {
    let live = &mfp_kms::LIVE;
    assert_eq!(step_of(&main_patch(live, 421, 422)), Some(Step::Main { from: 421, to: 422 }));
    assert_eq!(step_of(&main_patch(live, 418, 422)), Some(Step::Main { from: 418, to: 422 }));
    assert_eq!(step_of(&minor_patch(live, 421, 3, 4)), Some(Step::Minor { version: 421, from: 3, to: 4 }));
    assert_eq!(step_of(&minor_patch(live, 421, 1, 4)), Some(Step::Minor { version: 421, from: 1, to: 4 }));
    let test = &mfp_kms::TEST;
    assert_eq!(step_of(&main_patch(test, 1207, 1208)), Some(Step::Main { from: 1207, to: 1208 }));
    assert_eq!(step_of(&minor_patch(test, 1208, 1, 2)), Some(Step::Minor { version: 1208, from: 1, to: 2 }));
    // A name that is neither, one that leads back, and one that does not lead where the
    // patch is said to lead: nothing is made of those.
    let named = |name: &str, version: u32, minor: Option<u32>| {
        step_of(&Target { file_name: name.to_owned(), version, minor, ..main_patch(live, 421, 422) })
    };
    for (name, version, minor) in [
        ("some.patch", 422, None),
        ("00421to00422.exe", 422, None),
        ("00422to00421.patch", 421, None),
        ("00421to00422.patch", 423, None),
        ("00421to00422.patch", 422, Some(1)),
        ("00421-minor-03to04.patch", 421, None),
        ("00421-minor-03to04.patch", 421, Some(5)),
        ("00421-minor-03to04.patch", 422, Some(4)),
        ("00421-minor-04to04.patch", 421, Some(4)),
        ("00421-minor-00to01.patch", 421, Some(1)),
    ] {
        assert_eq!(named(name, version, minor), None, "{name} to {version} {minor:?}");
    }
}

/// The diagnostic holds a folder against the list the app hands it, where that reaches
/// further than its own, and says nothing of whose list it is: a version the app has
/// learnt is checked like any other. The list is a small made-up one here, and the folder
/// holds what it says.
#[cfg(windows)]
#[test]
fn a_diagnosis_holds_the_folder_against_the_list_the_app_has_added_to() {
    use std::sync::atomic::AtomicBool;

    use crate::diagnosis::{Asked, diagnose};

    let scratch = Scratch::new("known-diagnosed");
    let install = scratch.0.join("Maple");
    std::fs::create_dir_all(install.join("Data")).unwrap();
    std::fs::write(install.join(mfp_kms::LIVE.game_program), [1u8; 30]).unwrap();
    std::fs::write(install.join("Data").join("Base.wz"), [2u8; 40]).unwrap();
    let ends = Table::built_in(Server::Live).newest();
    let next = ends.version + 1;
    let learnt = Table::parse(&format!(
        "client live\nstate {} {}\nstate {next} 1\nMapleStory.exe\t0:0000000a:20\t1:0000000b:30\n\
         Data\\Base.wz\t0:0000000c:40\n",
        ends.version, ends.minor
    ))
    .unwrap();
    let asked = Asked {
        install: install.clone(),
        server: Server::Live,
        custom: true,
        game_running: false,
        writable: Some(true),
        shelf: None,
        room: None,
        vouched: None,
        time_the_line: false,
    };
    let row = |report: &str, name: &str| {
        let line = report.lines().find(|line| line.starts_with(&format!("{name}  ")));
        line.map(|line| line[name.len()..].trim().to_owned())
    };
    let label = State { version: next, minor: 1 }.label(&mfp_kms::LIVE);
    let report = diagnose(&asked, Some(learnt), "0.1.0", &AtomicBool::new(false)).unwrap().found().report;
    assert_eq!(row(&report, "검사 기준").as_deref(), Some("파일 크기 비교"), "{report}");
    assert_eq!(row(&report, "검사 대상 버전"), Some(label), "{report}");
    assert_eq!(row(&report, "정상 파일").as_deref(), Some("2개"), "{report}");
    assert_eq!(row(&report, "변경 파일").as_deref(), Some("없음"), "{report}");
    // Without it the folder is held against the list the diagnostic was built with, which
    // knows no version that the folder's two files are all of.
    let report = diagnose(&asked, None, "0.1.0", &AtomicBool::new(false)).unwrap().found().report;
    assert!(row(&report, "검사 대상 버전").is_some_and(|said| said.ends_with(" · 일치 버전 없음")), "{report}");
}
