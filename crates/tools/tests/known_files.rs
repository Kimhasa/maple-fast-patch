//! Tests the program that writes the tables of known file states: for a row of made-up
//! patches it writes, byte for byte, what it wrote when it worked a table out by itself.
//!
//! The working out is `mfp-check`'s now (`Table::learn`), which adds one patch at a time,
//! so that the app can grow a table by the patches it applies. The program used to read
//! every patch of the row first and write the table from all of them at once. That way of
//! working it out is kept here, as it was, for the new one to be held against.

/// The writer of made-up patch files that the engine's own tests use.
#[path = "../../engine/tests/support/mod.rs"]
mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use mfp_check::known::{Says, State, Step, Table};
use mfp_engine::Event;
use mfp_engine::plan::Layout;
use mfp_kms::Server;
use mfp_tools::fake_world::{self, HELD_DIR};
use support::{Op, PatchBuilder, Rng};

/// The program, as cargo built it for these tests.
const KNOWN_FILES: &str = env!("CARGO_BIN_EXE_known_files");
/// The stand-in for a game's programs, which a made-up world is made with.
const LAUNCHER: &str = env!("CARGO_BIN_EXE_fake_launcher");

/// How the program worked a table out before: from every patch of the row at once.
mod before {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    use mfp_engine::plan::{self, Action, Plan};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct State {
        version: u32,
        minor: u32,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Written {
        File { crc: u32, len: u64 },
        Gone,
    }

    #[derive(Default)]
    struct History {
        name: String,
        written: BTreeMap<usize, Written>,
        expected: BTreeMap<usize, u32>,
    }

    /// The table of the client called `server` for the row `patches`, as text, or what the
    /// program said was wrong with the row.
    pub fn table_of(server: &str, patches: &[PathBuf]) -> Result<String, String> {
        let mut states: Vec<State> = Vec::new();
        let mut files: BTreeMap<String, History> = BTreeMap::new();
        for path in patches {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let to = match (main_versions(path), states.last()) {
                (Some((from, to)), None) => {
                    states.push(State { version: from, minor: 0 });
                    State { version: to, minor: 1 }
                }
                (Some((from, to)), Some(last)) if last.version == from => State { version: to, minor: 1 },
                (Some((from, _)), Some(last)) => {
                    return Err(format!(
                        "{name} starts from {from}, and the patches before it lead to {}",
                        last.version
                    ));
                }
                (None, Some(last)) if last.minor >= 1 => State { version: last.version, minor: last.minor + 1 },
                (None, _) => return Err(format!("{name} is a minor patch, and no main patch comes before it")),
            };
            let (_, plan) = mfp_tools::read_patch(path).map_err(|err| err.to_string())?;
            let from = states.len() - 1;
            states.push(to);
            take(&plan, from, &mut files);
        }
        let broken = contradictions(&files);
        if !broken.is_empty() {
            return Err(format!(
                "{} files are not what the patch before left them as: the row of patches has a gap",
                broken.len()
            ));
        }
        Ok(table(server, &states, &files))
    }

    fn main_versions(file: &Path) -> Option<(u32, u32)> {
        let name = file.file_stem()?.to_str()?;
        let (from, to) = name.split_once("to")?;
        let number = |text: &str| if text.len() == 5 { text.parse::<u32>().ok() } else { None };
        Some((number(from)?, number(to)?))
    }

    fn take(plan: &Plan, from: usize, files: &mut BTreeMap<String, History>) {
        for (name, crc) in &plan.originals {
            history(files, name).expected.insert(from, *crc);
        }
        let mut gone_folders = Vec::new();
        for entry in &plan.entries {
            match &entry.action {
                Action::CreateDir => {}
                Action::Create { len, crc } => {
                    history(files, &entry.name).written.insert(from + 1, Written::File { crc: *crc, len: *len });
                }
                Action::Rebuild { old_crc, new_crc, new_len, .. } => {
                    let history = history(files, &entry.name);
                    if let Some(old) = old_crc {
                        history.expected.insert(from, *old);
                    }
                    history.written.insert(from + 1, Written::File { crc: *new_crc, len: *new_len });
                }
                Action::Delete => {
                    history(files, &entry.name);
                    gone_folders.push(plan::name_key(&entry.name));
                }
            }
        }
        for gone in gone_folders {
            let below = format!("{gone}\\");
            for (key, history) in files.iter_mut() {
                if *key == gone || key.starts_with(&below) {
                    history.written.entry(from + 1).or_insert(Written::Gone);
                }
            }
        }
    }

    fn history<'a>(files: &'a mut BTreeMap<String, History>, name: &str) -> &'a mut History {
        let history = files.entry(plan::name_key(name)).or_default();
        if history.name.is_empty() {
            history.name = name.trim_end_matches(['\\', '/']).replace('/', "\\");
        }
        history
    }

    fn at(history: &History, state: usize) -> Option<Written> {
        if let Some((_, written)) = history.written.range(..=state).next_back() {
            return Some(*written);
        }
        let first_write = history.written.keys().next().copied().unwrap_or(usize::MAX);
        history.expected.range(..first_write).next().map(|(_, crc)| Written::File { crc: *crc, len: u64::MAX })
    }

    fn contradictions(files: &BTreeMap<String, History>) -> Vec<String> {
        let mut found = Vec::new();
        for history in files.values() {
            for (state, expected) in &history.expected {
                match history.written.range(..=*state).next_back() {
                    Some((_, Written::File { crc, .. })) if crc != expected => {
                        found.push(format!(
                            "{} at state {state}: left as {crc:08x}, expected as {expected:08x}",
                            history.name
                        ));
                    }
                    Some((_, Written::Gone)) => {
                        found.push(format!("{} at state {state}: deleted, then expected", history.name))
                    }
                    _ => {}
                }
            }
            let first_write = history.written.keys().next().copied().unwrap_or(usize::MAX);
            let mut untouched = history.expected.range(..first_write).map(|(_, crc)| *crc);
            if let Some(first) = untouched.next()
                && untouched.any(|crc| crc != first)
            {
                found.push(format!("{}: expected as two different files while no patch wrote it", history.name));
            }
        }
        found
    }

    fn table(server: &str, states: &[State], files: &BTreeMap<String, History>) -> String {
        let mut text = String::new();
        text.push_str("# What the files of a client are after each patch. Written by the known_files program of\n");
        text.push_str("# mfp-tools from Nexon's patch files; not to be changed by hand.\n");
        text.push_str(&format!("client {server}\n"));
        for state in states {
            text.push_str(&format!("state {} {}\n", state.version, state.minor));
        }
        for history in files.values() {
            let mut line = history.name.clone();
            let mut last = None;
            for state in 0..states.len() {
                let now = at(history, state);
                if now == last || now.is_none() {
                    continue;
                }
                last = now;
                match now {
                    Some(Written::File { crc, len: u64::MAX }) => line.push_str(&format!("\t{state}:{crc:08x}")),
                    Some(Written::File { crc, len }) => line.push_str(&format!("\t{state}:{crc:08x}:{len}")),
                    Some(Written::Gone) => line.push_str(&format!("\t{state}:-")),
                    None => {}
                }
            }
            if last.is_some() {
                text.push_str(&line);
                text.push('\n');
            }
        }
        text
    }
}

/// Runs the program on the row `patches` for the client of `server`: the table it wrote,
/// or what it printed where it wrote none.
fn written(dir: &Path, server: Server, patches: &[PathBuf]) -> Result<String, String> {
    let out = dir.join("table.tsv");
    let _ = fs::remove_file(&out);
    let ran = Command::new(KNOWN_FILES).arg(&out).args(["--server", server.key()]).args(patches).output().unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
    match (ran.status.success(), fs::read_to_string(&out)) {
        (true, Ok(table)) => Ok(table),
        (true, Err(_)) => panic!("the program ended well and wrote no table: {said}"),
        (false, Ok(_)) => panic!("the program failed and wrote a table all the same: {said}"),
        (false, Err(_)) => Err(said),
    }
}

/// Holds what the program writes for a row of patches against what it wrote before: the
/// same table to the byte, or none where there was none, for the same reason. Hands back
/// the table.
fn assert_as_before(dir: &Path, server: Server, patches: &[PathBuf], what: &str) -> Option<String> {
    let (before, now) = (before::table_of(server.key(), patches), written(dir, server, patches));
    match (before, now) {
        (Ok(before), Ok(now)) => {
            assert!(before == now, "{what}: another table than before\n--- before\n{before}\n--- now\n{now}");
            // And it is one that is read back, and written again as it stands.
            let table = Table::parse(&now).unwrap_or_else(|why| panic!("{what}: the table is not read: {why}"));
            let comments: String =
                now.lines().filter(|line| line.starts_with('#')).map(|line| format!("{line}\n")).collect();
            assert!(format!("{comments}{}", table.text()) == now, "{what}: the table is written back as another");
            Some(now)
        }
        (Err(before), Err(now)) => {
            assert!(now.contains(&before), "{what}: refused for another reason than before ({before}): {now}");
            None
        }
        (before, now) => panic!("{what}: before {before:?}, now {now:?}"),
    }
}

#[test]
fn tables_of_a_made_up_world_are_written_as_before() {
    for server in Server::ALL {
        let dir = tempfile::tempdir().unwrap();
        let options = fake_world::Options { megabytes: 1, minors: 3, ..fake_world::Options::new(server) };
        let world = fake_world::make(&dir.path().join("world"), &options, Path::new(LAUNCHER), 0).unwrap();
        // Every main patch, and then every minor patch of the newest version: among them a
        // minor patch that names no file it starts from.
        let steps = world.steps();
        let row: Vec<PathBuf> =
            steps.iter().map(|patch| dir.path().join("world").join(HELD_DIR).join(&patch.path)).collect();
        assert_eq!((row.len(), steps.iter().filter(|patch| patch.originals == 0).count()), (5, 1));
        let what = server.key();
        let table = assert_as_before(dir.path(), server, &row, what).expect(what);
        let table = Table::parse(&table).unwrap();
        let newest = world.newest();
        assert_eq!((table.server, table.states.len()), (server, 6), "{what}");
        assert_eq!(table.newest(), State { version: newest.number, minor: newest.minor }, "{what}");
        // A row that begins later is a table that begins later, and one cut short ends sooner.
        assert!(assert_as_before(dir.path(), server, &row[1..], what).is_some(), "{what}");
        assert!(assert_as_before(dir.path(), server, &row[..2], what).is_some(), "{what}");
        // A row with a patch left out has a gap, and no table is written of it: the patch
        // after the one that is left out starts from files the one before it has not made.
        // A minor patch that no main patch comes before is no row at all.
        let gap: Vec<PathBuf> =
            row.iter().enumerate().filter(|(at, _)| *at != 3).map(|(_, path)| path.clone()).collect();
        assert!(assert_as_before(dir.path(), server, &gap, what).is_none(), "{what}");
        assert!(assert_as_before(dir.path(), server, &row[2..], what).is_none(), "{what}");
        // Nor of a main patch that starts from another version than the one before it led to.
        let twice = [row[0].clone(), row[0].clone()];
        assert!(assert_as_before(dir.path(), server, &twice, what).is_none(), "{what}");
    }
}

/// The app reads no patch file for the table it keeps: a run hands on what the engine read
/// of the patch it applied, and the table grows by that, run after run. A table that grew
/// so is the table the program writes of the same patch files.
#[test]
fn table_grown_by_what_runs_hand_on_is_the_table_the_program_writes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("world");
    let options = fake_world::Options { megabytes: 1, minors: 3, ..fake_world::Options::new(Server::Live) };
    let world = fake_world::make(&root, &options, Path::new(LAUNCHER), 0).unwrap();
    let install = fake_world::install_dir(&root);
    let (mut table, mut row) = (None, Vec::new());
    for patch in world.steps() {
        let file = root.join(HELD_DIR).join(&patch.path);
        let mut handed = None;
        support::run(&support::options(&install, &file), &support::GO, &mut |event| {
            if let Event::Plan(plan) = event {
                handed = Some(plan);
            }
        })
        .unwrap();
        let plan = handed.expect("the run handed on nothing of its patch");
        // Which patch it is, the app knows from the address it fetched the file from.
        let step = match patch.to.minor {
            1 => Step::Main { from: patch.from.number, to: patch.to.number },
            minor => Step::Minor { version: patch.to.number, from: patch.from.minor, to: minor },
        };
        let table = table.get_or_insert_with(|| Table::beginning_at(Server::Live, step.from()));
        table.learn(step, &Says::of(&plan)).unwrap();
        row.push(file);
    }
    assert_eq!(world.version_of(&install), Some(world.newest()));
    let written = written(dir.path(), Server::Live, &row).unwrap();
    let grown = table.unwrap().text();
    assert!(
        written.ends_with(&grown),
        "another table than the program writes\n--- grown\n{grown}\n--- written\n{written}"
    );
    assert!(written[..written.len() - grown.len()].lines().all(|line| line.starts_with('#')));
}

/// A name of the made-up client as one patch happens to write it: with either separator,
/// and in letters of either case. Windows takes them all for one file.
fn spelt(name: &str, rng: &mut Rng) -> String {
    let name = if rng.chance(20) { name.replace('\\', "/") } else { name.to_owned() };
    match rng.below(6) {
        0 => name.to_uppercase(),
        1 => name.to_lowercase(),
        _ => name,
    }
}

/// What a file of the made-up client holds: a few made-up bytes.
fn some_bytes(rng: &mut Rng) -> Vec<u8> {
    let len = 8 + rng.below(40);
    rng.bytes(len)
}

/// Writes a row of made-up patch files into `dir`, all chosen from `seed`, and hands back
/// their paths in the order they follow one another in.
///
/// The patches are true to a made-up client: what a patch says a file was is what the
/// patch before made of it. They rebuild files, bring files whole, name files they only
/// start from, delete files and whole folders, write files anew below a folder they delete,
/// and come in both layouts. With `broken`, one patch of the row says of a file it starts
/// from that it was something else: the row has a gap.
fn made_up_row(dir: &Path, seed: u64, broken: bool) -> Vec<PathBuf> {
    let mut rng = Rng::new(seed);
    let names: Vec<String> = (0..3)
        .flat_map(|folder| (0..4).map(move |file| format!(r"Data\Dir{folder}\File_{file}.wz")))
        .chain((0..3).map(|file| format!("Top_{file}.dll")))
        .collect();
    // What the client's files hold. A file that is not here is not there.
    let mut files: BTreeMap<String, Vec<u8>> = names.iter().map(|name| (name.clone(), some_bytes(&mut rng))).collect();
    // The files a patch of the row has said something of: what they were, or what they are.
    let mut named: BTreeSet<String> = BTreeSet::new();
    let (mut version, mut minor) = (900u32, 1u32);
    let count = 2 + rng.below(5);
    let breaks_at = broken.then(|| 1 + rng.below(count - 1));
    let mut row = Vec::new();
    for at in 0..count {
        let lies = breaks_at == Some(at);
        // The first patch has the table of what it starts from, and so has the one that lies.
        let layout = if at > 0 && !lies && rng.chance(25) { Layout::PerEntry } else { Layout::Table };
        let tabled = layout == Layout::Table;
        let mut builder = PatchBuilder::new(layout);
        let mut wrote = BTreeSet::new();
        // The lie is told of a file that is there and that a patch before has named: the
        // table knows what that file is.
        let lied_of = names.iter().find(|name| lies && files.contains_key(*name) && named.contains(*name)).cloned();
        assert_eq!(lied_of.is_some(), lies, "seed {seed}: no file to lie about");
        for name in &names {
            let held = files.get(name).cloned();
            if lied_of.as_ref() == Some(name) {
                builder.original(&spelt(name, &mut rng), b"something else");
                continue;
            }
            // The first patch names most of the files it starts from, as a main patch does.
            // The others are first heard of when a later patch starts from them.
            if let (0, Some(old), true) = (at, &held, rng.chance(70)) {
                builder.original(&spelt(name, &mut rng), old);
                named.insert(name.clone());
            }
            match (rng.below(10), held) {
                (0..=2, Some(old)) => {
                    let new = some_bytes(&mut rng);
                    builder.original(&spelt(name, &mut rng), &old);
                    builder.rebuild(&spelt(name, &mut rng), &old, &new, &[Op::Literal(new.clone())]);
                    files.insert(name.clone(), new);
                    wrote.insert(name.clone());
                    named.insert(name.clone());
                }
                (3, held) => {
                    // As it was, now and then: a file that is written and stays what it is.
                    let new = held.filter(|_| rng.chance(30)).unwrap_or_else(|| some_bytes(&mut rng));
                    builder.create(&spelt(name, &mut rng), &new);
                    files.insert(name.clone(), new);
                    wrote.insert(name.clone());
                    named.insert(name.clone());
                }
                (4, Some(_)) => {
                    builder.delete(&spelt(name, &mut rng));
                    files.remove(name);
                }
                // Only the table at the front of a patch file names a file it does not write.
                (5..=6, Some(old)) if tabled => {
                    builder.original(&spelt(name, &mut rng), &old);
                    named.insert(name.clone());
                }
                _ => {}
            }
        }
        // A folder goes with what is below it, but for what this patch wrote there.
        if rng.chance(30) {
            let folder = format!(r"Data\Dir{}", rng.below(3));
            let ending = if rng.chance(50) { "\\" } else { "" };
            builder.delete(&format!("{}{ending}", spelt(&folder, &mut rng)));
            files.retain(|name, _| !name.starts_with(&format!("{folder}\\")) || wrote.contains(name));
        }
        if rng.chance(30) {
            builder.create_dir(&format!(r"Data\Event{at}"));
        }
        // The first patch is a main patch, and so is one in four of the others.
        let name = if at == 0 || rng.chance(25) {
            let to = version + 1 + rng.below(2) as u32;
            let name = format!("{version:05}to{to:05}.patch");
            (version, minor) = (to, 1);
            name
        } else {
            minor += 1;
            format!("{version:05}-{:02}to{minor:02}.patch", minor - 1)
        };
        let path = dir.join(name);
        builder.write(&path);
        row.push(path);
    }
    row
}

#[test]
fn tables_of_made_up_rows_of_patches_are_written_as_before() {
    let dir = tempfile::tempdir().unwrap();
    let (mut tables, mut refused) = (0, 0);
    // What the tables hold of the kinds of lines there are, so that it is known that the
    // rows are not all of one kind: files that are gone, folders that are, files that came
    // back after they were gone, files known from the first state on by what a later patch
    // starts from, and files that were written more than once.
    let (mut gone, mut folders, mut back, mut known_late, mut rewritten) = (0, 0, 0, 0, 0);
    for seed in 1..=60 {
        let rows = dir.path().join(format!("row-{seed}"));
        fs::create_dir(&rows).unwrap();
        let broken = seed % 4 == 0;
        let row = made_up_row(&rows, seed, broken);
        let what = format!("seed {seed}");
        match assert_as_before(dir.path(), Server::Live, &row, &what) {
            Some(table) => {
                assert!(!broken, "{what}: a table was written of a row with a gap");
                // Every patch of the row is a state of the table, after the one it begins at.
                assert_eq!(Table::parse(&table).unwrap().states.len(), row.len() + 1, "{what}");
                tables += 1;
                for line in table.lines().filter(|line| line.contains('\t')) {
                    let fields: Vec<&str> = line.split('\t').collect();
                    let is_gone = |field: &&str| field.ends_with(":-");
                    gone += usize::from(fields[1..].iter().any(is_gone));
                    folders += usize::from(!fields[0].contains('.'));
                    back += usize::from(fields[1..].iter().rev().skip(1).any(is_gone));
                    known_late += usize::from(fields.len() == 2 && fields[1].starts_with("0:"));
                    rewritten +=
                        usize::from(fields[1..].iter().filter(|field| field.matches(':').count() == 2).count() > 1);
                }
            }
            None => {
                assert!(broken, "{what}: no table was written of a row without a gap");
                refused += 1;
            }
        }
    }
    assert_eq!((tables, refused), (45, 15));
    for (what, lines) in [
        ("a file that is gone", gone),
        ("a folder that is gone", folders),
        ("a file that came back", back),
        ("a file known by what a patch starts from alone", known_late),
        ("a file written more than once", rewritten),
    ] {
        assert!(lines >= 10, "{lines} lines of {what} in all the tables");
    }
}
