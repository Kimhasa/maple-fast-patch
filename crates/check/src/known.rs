//! What the files of a client are known to be, version by version.
//!
//! A patch file says of every file it writes what the new file's checksum and length are,
//! and of every file it starts from what its checksum was. The `known_files` program of
//! `mfp-tools` reads a row of patch files and writes that down as a table; the tables for
//! the versions the two clients are at are built into this crate. A folder is held against
//! them to tell which version and minor version it is at, without the registry and without
//! a next patch on the server.
//!
//! To write the tables anew after a patch (the live client's, from the last main patch and
//! every minor patch since, in order):
//!
//! ```text
//! cargo run --release -p mfp-tools --bin known_files -- crates\check\data\live.tsv --server live
//!     00421to00422.patch 01to02.patch 02to03.patch
//! ```
//!
//! A table is plain text. `client live` names the client. Each `state <version> <minor>`
//! line is a point the patches lead through, oldest first, where minor `0` stands for the
//! last minor of that version, whichever it was. Every other line is a file: its name and,
//! after tabs, what it is from which state on: `2:1a2b3c4d:1048576` (from the third state
//! on, this checksum and this length), `0:1a2b3c4d` (the length is not known) or `4:-`
//! (gone). Before the first state a line names, nothing is known of the file.
//!
//! A file no patch names is not in the table. Nothing is known of it, which is not the same
//! as it being wrong.
//!
//! A table grows by one patch at a time: [`Table::learn`] adds the state a patch leads to,
//! from what the patch says ([`Says`]). The `known_files` program makes its tables that
//! way, and so does the app: when it has applied a patch that came out after its tables
//! were made, it adds that patch to a table it keeps, and hands the table in for a folder
//! to be held against where it reaches further than the one built in
//! ([`Table::reaches_past`]). [`Table::text`] writes a table down as [`Table::parse`] reads
//! it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use mfp_engine::plan::{self, Action, Plan};
use mfp_kms::{Client, Server};

/// A point in the life of a client: a main version as the patch files count it, and a minor
/// version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct State {
    pub version: u32,
    /// Zero stands for the last minor of the version, whichever number that was: a main
    /// patch starts from there and does not say.
    pub minor: u32,
}

impl State {
    /// The state as it is shown, the way Nexon's notices write a version:
    /// `Ver 1.2.421 마이너버전(4)`, `Ver 1.2.421` for the first minor, and
    /// `Ver 1.2.420 (마지막 마이너)`.
    pub fn label(&self, client: &Client) -> String {
        let version = format!("Ver {}", client.version_label(self.version));
        match self.minor {
            0 => format!("{version} (마지막 마이너)"),
            1 => version,
            minor => format!("{version} 마이너버전({minor})"),
        }
    }

    /// The state a line of the game's own patcher names: `00421_04` is minor 4 of version
    /// 421.
    pub fn logged(log: &str) -> Option<State> {
        let (version, minor) = log.split_once('_')?;
        Some(State { version: version.parse().ok()?, minor: minor.parse().ok()? })
    }

    /// The state the game's program of `client` carries as its file version: the live game's
    /// program carries `1.421.4.0` at minor 4 of 1.2.421.
    ///
    /// What the test world's program carries has not been seen, and its patch files count the
    /// versions a thousand ahead of what Nexon writes, so nothing is read from it.
    pub fn carried(client: Server, file_version: [u16; 4]) -> Option<State> {
        let [1, version, minor, _] = file_version else { return None };
        let known_form = client == Server::Live && version >= 1 && minor >= 1;
        known_form.then_some(State { version: u32::from(version), minor: u32::from(minor) })
    }

    /// Where the state stands in time among the states of one client. The last minor of a
    /// version comes after every minor that has a number.
    pub fn order(&self) -> (u32, u32) {
        (self.version, if self.minor == 0 { u32::MAX } else { self.minor })
    }
}

/// What a file is expected to be at a state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    /// The file is there, with this checksum, and with this length where a patch said it.
    File { crc: u32, len: Option<u64> },
    /// The file was deleted.
    Gone,
}

/// Where what a [`Sheet`] says comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A table: the one built into this program, or one that is gone by in its place.
    Table,
    /// The start of a patch file on Nexon's server.
    Server,
}

/// Everything that is known of the files of a client at one state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    pub state: State,
    pub source: Source,
    /// The files by the form of their names that names are compared in (see [`key`]), each
    /// with its name as a patch writes it.
    pub files: BTreeMap<String, (String, Expect)>,
}

impl Sheet {
    /// A sheet of what a patch file starts from: the checksums in the table at its start.
    pub fn from_originals(state: State, originals: &BTreeMap<String, u32>) -> Sheet {
        let files = originals
            .iter()
            .map(|(name, crc)| (key(name), (name.replace('/', "\\"), Expect::File { crc: *crc, len: None })))
            .collect();
        Sheet { state, source: Source::Server, files }
    }

    /// How many files the sheet expects to be there.
    pub fn present(&self) -> usize {
        self.files.values().filter(|(_, expect)| matches!(expect, Expect::File { .. })).count()
    }
}

/// A name in the form names are compared in: Windows takes `Data\A.wz` and `data/a.wz` for
/// one file.
pub fn key(name: &str) -> String {
    plan::name_key(name)
}

/// One line of a table: a file and what it is from which state on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    name: String,
    /// The number of a state, and what the file is from there on. In order.
    changes: Vec<(usize, Expect)>,
}

impl Row {
    /// The file is `expect` from the state numbered `state` on. Nothing is noted where it
    /// was that already.
    fn becomes(&mut self, state: usize, expect: Expect) {
        if self.changes.last().is_none_or(|(_, last)| *last != expect) {
            self.changes.push((state, expect));
        }
    }
}

/// Which patch of a client a patch file is: the state it starts from and the one it leads
/// to. A patch file does not say this of itself. Its address on Nexon's server does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// A main patch: from the last minor of version `from`, whichever that was, to the
    /// first minor of version `to`.
    Main { from: u32, to: u32 },
    /// A minor patch of `version`: from its minor `from` to its minor `to`.
    Minor { version: u32, from: u32, to: u32 },
}

impl Step {
    /// The state the patch starts from. For a main patch that is the last minor of the
    /// version, written as minor `0`.
    pub fn from(&self) -> State {
        match *self {
            Step::Main { from, .. } => State { version: from, minor: 0 },
            Step::Minor { version, from, .. } => State { version, minor: from },
        }
    }

    /// The state the patch leads to.
    pub fn to(&self) -> State {
        match *self {
            Step::Main { to, .. } => State { version: to, minor: 1 },
            Step::Minor { version, to, .. } => State { version, minor: to },
        }
    }
}

/// What a patch file says of one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Said {
    /// The name as the patch first writes it.
    name: String,
    /// The checksum the file has to have before the patch.
    expected: Option<u32>,
    /// What the patch makes of the file.
    written: Option<Expect>,
}

/// What one patch file says of the files of a client: of every file it writes, what the new
/// file's checksum and length are, of every file it starts from, what its checksum was, and
/// which names it deletes. All of it is in the [`Plan`] the engine reads from a patch file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Says {
    /// The files the patch names, by the form names are compared in (see [`key`]).
    files: BTreeMap<String, Said>,
    /// The names it deletes, in that form.
    gone: Vec<String>,
}

impl Says {
    /// What the patch file that `plan` was read from says.
    pub fn of(plan: &Plan) -> Says {
        let mut says = Says::default();
        for (name, crc) in &plan.originals {
            says.said(name).expected = Some(*crc);
        }
        for entry in &plan.entries {
            match &entry.action {
                Action::CreateDir => {}
                Action::Create { len, crc } => {
                    says.said(&entry.name).written = Some(Expect::File { crc: *crc, len: Some(*len) });
                }
                Action::Rebuild { old_crc, new_crc, new_len, .. } => {
                    let said = says.said(&entry.name);
                    if let Some(old) = old_crc {
                        said.expected = Some(*old);
                    }
                    said.written = Some(Expect::File { crc: *new_crc, len: Some(*new_len) });
                }
                // A delete names a file or a folder, and the name does not always say
                // which. Whatever lies below the name goes with it.
                Action::Delete => {
                    says.said(&entry.name);
                    says.gone.push(key(&entry.name));
                }
            }
        }
        says
    }

    /// What is said of the file a patch calls `name`, begun if this is the first word of it.
    fn said(&mut self, name: &str) -> &mut Said {
        let said = self.files.entry(key(name)).or_default();
        if said.name.is_empty() {
            said.name = name.trim_end_matches(['\\', '/']).replace('/', "\\");
        }
        said
    }
}

/// What adding a patch to a table came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Learnt {
    /// The state the table ends at now.
    pub to: State,
    /// How many of the files the patch starts from the table knew already, each as the
    /// patch expects it. A main patch does not say which minor it starts from: with none
    /// of these, nothing has shown that it starts where the table ended.
    pub confirmed: usize,
}

/// Why a patch was not added to a table. The table is as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unfit {
    /// The patch starts from `from`, and the table ends at `ends_at`.
    StartsElsewhere { from: State, ends_at: State },
    /// Files the patch starts from are not what the table says they are at the state it
    /// ends at: a patch between the two is missing. One line for each such file, in the
    /// words the `known_files` program prints.
    Contradicts(Vec<String>),
}

/// A table of known file states of one client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub server: Server,
    /// The states the table knows, oldest first.
    pub states: Vec<State>,
    rows: Vec<Row>,
}

const LIVE: &str = include_str!("../data/live.tsv");
const TEST: &str = include_str!("../data/test.tsv");

impl Table {
    /// The table built into this program for the client of `server`.
    pub fn built_in(server: Server) -> &'static Table {
        static TABLES: OnceLock<[Table; 2]> = OnceLock::new();
        let tables = TABLES.get_or_init(|| {
            // Both are checked by a test, so a table that cannot be read never ships.
            [LIVE, TEST].map(|text| Table::parse(text).expect("a built-in table cannot be read"))
        });
        match server {
            Server::Live => &tables[0],
            Server::Test => &tables[1],
        }
    }

    /// Reads a table as the `known_files` program writes it.
    pub fn parse(text: &str) -> Result<Table, String> {
        let mut server = None;
        let mut states = Vec::new();
        let mut rows = Vec::new();
        let mut named = BTreeSet::new();
        for (number, line) in text.lines().enumerate() {
            let wrong = |what: &str| format!("line {}: {what}", number + 1);
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(name) = line.strip_prefix("client ") {
                server = Some(Server::from_key(name).ok_or_else(|| wrong("a client that is not known"))?);
                continue;
            }
            if let Some(state) = line.strip_prefix("state ") {
                let numbers = state.split_once(' ').and_then(|(version, minor)| {
                    Some(State { version: version.parse().ok()?, minor: minor.parse().ok()? })
                });
                states.push(numbers.ok_or_else(|| wrong("a state without its two numbers"))?);
                continue;
            }
            let mut fields = line.split('\t');
            let name = fields.next().unwrap_or_default();
            // The names decide which files are read, so they are held to what a patch file
            // may name.
            plan::relative_path(name).map_err(|_| wrong("a name that leaves the folder"))?;
            // Two lines for one file would say two things of it.
            if !named.insert(key(name)) {
                return Err(wrong("a file that has a line already"));
            }
            let mut changes = Vec::new();
            for field in fields {
                let mut parts = field.split(':');
                let state: usize =
                    parts.next().and_then(|state| state.parse().ok()).ok_or_else(|| wrong("no state number"))?;
                let expect = match (parts.next(), parts.next()) {
                    (Some("-"), None) => Expect::Gone,
                    (Some(crc), len) => Expect::File {
                        crc: u32::from_str_radix(crc, 16).map_err(|_| wrong("a checksum that is no number"))?,
                        len: match len {
                            Some(len) => Some(len.parse().map_err(|_| wrong("a length that is no number"))?),
                            None => None,
                        },
                    },
                    (None, _) => return Err(wrong("a state without what the file is there")),
                };
                if state >= states.len() || changes.last().is_some_and(|(last, _)| *last >= state) {
                    return Err(wrong("states out of order"));
                }
                changes.push((state, expect));
            }
            if changes.is_empty() {
                return Err(wrong("a file of which nothing is said"));
            }
            rows.push(Row { name: name.to_owned(), changes });
        }
        let server = server.ok_or("no client is named")?;
        if states.is_empty() {
            return Err("no state is named".to_owned());
        }
        Ok(Table { server, states, rows })
    }

    /// The newest state the table knows.
    pub fn newest(&self) -> State {
        *self.states.last().expect("a table has a state")
    }

    /// Whether the table is of the client `other` is of and knows a state newer than any
    /// that `other` knows.
    pub fn reaches_past(&self, other: &Table) -> bool {
        self.server == other.server && self.newest().order() > other.newest().order()
    }

    /// A table of the client of `server` that knows nothing yet but where it begins: at
    /// `state`, which the first patch that is added starts from.
    pub fn beginning_at(server: Server, state: State) -> Table {
        Table { server, states: vec![state], rows: Vec::new() }
    }

    /// Adds what a patch says to the table: the state the patch leads to, and what the
    /// files are there. A table that the patch does not fit is left as it was.
    ///
    /// The patch has to start from the state the table ends at. For a minor patch that is
    /// the minor it starts from. A main patch starts from the last minor of a version and
    /// does not say which that was: it is taken to start where the table ends when that is
    /// a state of the version it starts from, and whether it does shows in the files.
    ///
    /// Every file the patch starts from has to be what the table says it is at the state
    /// it ends at, where the table says. A file that is something else there, or gone, was
    /// changed by a patch the table has not had. That would leave a gap in the table, and
    /// nothing is added.
    ///
    /// What the patch writes is what its files are at the new state, a name it deletes is
    /// gone there with everything below it, and every other file is what it was. A file the
    /// patch starts from that no patch before it named was that file all along: it is in
    /// the table from the first state on, by its checksum and without a length.
    pub fn learn(&mut self, step: Step, patch: &Says) -> Result<Learnt, Unfit> {
        let ends_at = self.newest();
        let starts_there = match step {
            Step::Main { from, .. } => ends_at.version == from,
            Step::Minor { version, from, .. } => from >= 1 && ends_at == State { version, minor: from },
        };
        if !starts_there {
            return Err(Unfit::StartsElsewhere { from: step.from(), ends_at });
        }
        let from = self.states.len() - 1;
        let mut rows: BTreeMap<String, Row> = BTreeMap::new();
        for row in &self.rows {
            rows.entry(key(&row.name)).or_insert_with(|| row.clone());
        }

        let (mut confirmed, mut against) = (0, Vec::new());
        for (key, said) in &patch.files {
            let (Some(expected), Some(row)) = (said.expected, rows.get(key)) else { continue };
            let name = &row.name;
            match row.changes[..] {
                [.., (_, Expect::File { crc, .. })] if crc == expected => confirmed += 1,
                // Known only as what a patch started from, which no patch has written since.
                [(0, Expect::File { len: None, .. })] => {
                    against.push(format!("{name}: expected as two different files while no patch wrote it"));
                }
                [.., (_, Expect::File { crc, .. })] => {
                    against.push(format!("{name} at state {from}: left as {crc:08x}, expected as {expected:08x}"));
                }
                [.., (_, Expect::Gone)] => against.push(format!("{name} at state {from}: deleted, then expected")),
                [] => {}
            }
        }
        if !against.is_empty() {
            return Err(Unfit::Contradicts(against));
        }

        let (to, at) = (step.to(), from + 1);
        for (key, said) in &patch.files {
            let row = rows.entry(key.clone()).or_insert_with(|| Row { name: said.name.clone(), changes: Vec::new() });
            if let (true, Some(crc)) = (row.changes.is_empty(), said.expected) {
                row.changes.push((0, Expect::File { crc, len: None }));
            }
            if let Some(written) = said.written {
                row.becomes(at, written);
            }
        }
        for gone in &patch.gone {
            let below = format!("{gone}\\");
            for (key, row) in &mut rows {
                // A patch that deletes a name and writes it anew has written it.
                let written = patch.files.get(key).is_some_and(|said| said.written.is_some());
                if (key == gone || key.starts_with(&below)) && !written {
                    row.becomes(at, Expect::Gone);
                }
            }
        }
        self.states.push(to);
        self.rows = rows.into_values().filter(|row| !row.changes.is_empty()).collect();
        Ok(Learnt { to, confirmed })
    }

    /// The table as text, which [`Table::parse`] reads back. A line names the client, one
    /// line each names the states, and then each file has its line: its name and, after
    /// tabs, what it is from which state on, as `state:checksum:length`, `state:checksum`
    /// where the length is not known, and `state:-` where the file is gone.
    pub fn text(&self) -> String {
        let mut text = format!("client {}\n", self.server.key());
        for state in &self.states {
            text.push_str(&format!("state {} {}\n", state.version, state.minor));
        }
        for row in &self.rows {
            text.push_str(&row.name);
            for (state, expect) in &row.changes {
                text.push_str(&match expect {
                    Expect::File { crc, len: None } => format!("\t{state}:{crc:08x}"),
                    Expect::File { crc, len: Some(len) } => format!("\t{state}:{crc:08x}:{len}"),
                    Expect::Gone => format!("\t{state}:-"),
                });
            }
            text.push('\n');
        }
        text
    }

    /// What the file `name` is at the state numbered `state`, or `None` when the table does
    /// not say.
    pub fn at(&self, name: &str, state: usize) -> Option<Expect> {
        let wanted = key(name);
        let row = self.rows.iter().find(|row| key(&row.name) == wanted)?;
        expect_at(row, state)
    }

    /// One sheet for each state of the table, oldest first.
    pub fn sheets(&self) -> Vec<Sheet> {
        let sheet = |number: usize| {
            let files =
                self.rows.iter().filter_map(|row| Some((key(&row.name), (row.name.clone(), expect_at(row, number)?))));
            Sheet { state: self.states[number], source: Source::Table, files: files.collect() }
        };
        (0..self.states.len()).map(sheet).collect()
    }
}

/// What a row says of its file at the state numbered `state`.
fn expect_at(row: &Row, state: usize) -> Option<Expect> {
    row.changes.iter().rev().find(|(from, _)| *from <= state).map(|(_, expect)| *expect)
}

#[cfg(test)]
mod tests {
    use mfp_engine::plan::{Entry, Layout};

    use super::*;

    const SMALL: &str = "# a comment\nclient live\nstate 900 0\nstate 901 1\nstate 901 2\n\
        Data\\Base.wz\t0:0000000a\n\
        Data\\Map.wz\t0:0000000b\t1:0000000c:300\t2:0000000d:400\n\
        Data\\New.wz\t1:0000000e:50\n\
        Data\\Old.wz\t0:0000000f\t2:-\n";

    #[test]
    fn table_says_what_a_file_is_at_each_state() {
        let table = Table::parse(SMALL).unwrap();
        assert_eq!(table.server, Server::Live);
        assert_eq!(table.states.len(), 3);
        assert_eq!(table.newest(), State { version: 901, minor: 2 });
        let file = |crc: u32, len: Option<u64>| Some(Expect::File { crc, len });
        // Never written by a patch: the same at every state, and its length is not known.
        assert_eq!([0, 1, 2].map(|state| table.at(r"Data\Base.wz", state)), [file(0xa, None); 3]);
        // Written twice.
        assert_eq!(table.at(r"Data\Map.wz", 0), file(0xb, None));
        assert_eq!(table.at(r"Data\Map.wz", 1), file(0xc, Some(300)));
        assert_eq!(table.at(r"Data\Map.wz", 2), file(0xd, Some(400)));
        // Nothing is known before the patch that made it, and a deleted file is gone.
        assert_eq!(table.at(r"Data\New.wz", 0), None);
        assert_eq!(table.at(r"Data\New.wz", 2), file(0xe, Some(50)));
        assert_eq!(table.at(r"Data\Old.wz", 1), file(0xf, None));
        assert_eq!(table.at(r"Data\Old.wz", 2), Some(Expect::Gone));
        // Names are compared the way Windows compares them, and a file no patch names is
        // not known.
        assert_eq!(table.at("data/MAP.WZ", 1), file(0xc, Some(300)));
        assert_eq!(table.at(r"Data\Other.wz", 2), None);
    }

    #[test]
    fn each_state_has_a_sheet_of_what_is_known_there() {
        let sheets = Table::parse(SMALL).unwrap().sheets();
        assert_eq!(sheets.iter().map(|sheet| sheet.files.len()).collect::<Vec<_>>(), [3, 4, 4]);
        assert_eq!(sheets.iter().map(Sheet::present).collect::<Vec<_>>(), [3, 4, 3]);
        assert!(sheets.iter().all(|sheet| sheet.source == Source::Table));
        assert_eq!(
            sheets[1].files[r"data\new.wz"],
            (r"Data\New.wz".to_owned(), Expect::File { crc: 0xe, len: Some(50) })
        );
    }

    #[test]
    fn table_that_is_not_one_is_refused() {
        for (text, why) in [
            ("state 900 0\nData\\A.wz\t0:0000000a\n", "no client"),
            ("client live\nData\\A.wz\t0:0000000a\n", "no state"),
            ("client other\nstate 900 0\n", "an unknown client"),
            ("client live\nstate 900\n", "half a state"),
            ("client live\nstate 900 0\nData\\A.wz\n", "a file of which nothing is said"),
            ("client live\nstate 900 0\nData\\A.wz\t1:0000000a\n", "a state the table does not have"),
            ("client live\nstate 900 0\nstate 901 1\nData\\A.wz\t1:0000000a\t0:0000000b\n", "states out of order"),
            ("client live\nstate 900 0\nData\\A.wz\t0:xyz\n", "a checksum that is no number"),
            ("client live\nstate 900 0\nData\\A.wz\t0:0000000a:big\n", "a length that is no number"),
            ("client live\nstate 900 0\n..\\Windows\\a.dll\t0:0000000a\n", "a name that leaves the folder"),
            ("client live\nstate 900 0\nData\\A.wz\t0:0000000a\ndata/a.WZ\t0:0000000b\n", "a file with two lines"),
        ] {
            assert!(Table::parse(text).is_err(), "{why} was accepted");
        }
    }

    #[test]
    fn built_in_tables_can_be_read_and_know_the_versions_they_were_made_for() {
        let live = Table::built_in(Server::Live);
        assert_eq!(live.server, Server::Live);
        assert!(live.newest().order() >= (421, 4), "{:?}", live.newest());
        let test = Table::built_in(Server::Test);
        assert_eq!(test.server, Server::Test);
        assert!(test.newest().order() >= (1208, 2), "{:?}", test.newest());
        for table in [live, test] {
            // The first state is where a main patch starts from, and the states follow in order.
            assert_eq!(table.states[0].minor, 0);
            assert!(table.states.windows(2).all(|pair| pair[0].order() < pair[1].order()));
            // The newest sheet names the game's own program and more than a thousand files.
            let newest = table.sheets().pop().unwrap();
            assert!(newest.present() > 1000, "{}", newest.present());
            assert!(newest.files.contains_key(&key(table.server.client().game_program)));
        }
    }

    #[test]
    fn states_are_shown_as_nexon_writes_versions() {
        let (live, test) = (&mfp_kms::LIVE, &mfp_kms::TEST);
        assert_eq!(State { version: 421, minor: 4 }.label(live), "Ver 1.2.421 마이너버전(4)");
        assert_eq!(State { version: 421, minor: 1 }.label(live), "Ver 1.2.421");
        assert_eq!(State { version: 420, minor: 0 }.label(live), "Ver 1.2.420 (마지막 마이너)");
        assert_eq!(State { version: 1208, minor: 2 }.label(test), "Ver 1.2.208 마이너버전(2)");
        // The last minor of a version comes after its numbered ones and before the next version.
        let order = |version, minor| State { version, minor }.order();
        assert!(order(420, 3) < order(420, 0) && order(420, 0) < order(421, 1));
    }

    /// A made-up patch, as the engine reads one: the files it starts from, and its entries.
    fn patch(originals: &[(&str, u32)], entries: Vec<Entry>) -> Says {
        Says::of(&Plan {
            layout: Layout::Table,
            originals: originals.iter().map(|(name, crc)| ((*name).to_owned(), *crc)).collect(),
            entries,
            contents_len: 0,
            reach: BTreeMap::new(),
        })
    }

    fn entry(name: &str, action: Action) -> Entry {
        Entry { name: name.to_owned(), action }
    }

    fn creates(name: &str, crc: u32, len: u64) -> Entry {
        entry(name, Action::Create { len, crc })
    }

    fn rebuilds(name: &str, old_crc: Option<u32>, new_crc: u32, new_len: u64) -> Entry {
        entry(name, Action::Rebuild { old_crc, new_crc, new_len, sources: BTreeSet::new() })
    }

    fn deletes(name: &str) -> Entry {
        entry(name, Action::Delete)
    }

    /// The main patch from 900 to 901 that the tests of [`Table::learn`] begin with.
    fn main_patch() -> Says {
        patch(
            &[(r"Data\Base.wz", 0xa), ("Data/Map.wz", 0xb), (r"Data\Old.wz", 0xf), (r"Data\Dir\In.wz", 0x1)],
            vec![
                rebuilds(r"Data\Map.wz", Some(0xb), 0xc, 300),
                creates(r"Data\New.wz", 0xe, 50),
                entry(r"Data\Fresh", Action::CreateDir),
            ],
        )
    }

    /// The table that patch makes of one that begins at 900.
    fn after_main_patch() -> Table {
        let mut table = Table::beginning_at(Server::Live, State { version: 900, minor: 0 });
        table.learn(Step::Main { from: 900, to: 901 }, &main_patch()).unwrap();
        table
    }

    #[test]
    fn table_grows_by_what_a_main_patch_and_its_minor_patches_say() {
        let mut table = after_main_patch();
        // A file the patch starts from was that file before it: known from the first state
        // on, by its checksum alone. What it writes is known from the new state on, with
        // its length. A folder it makes is no file. The name is the one first written.
        assert_eq!(
            table.text(),
            "client live\nstate 900 0\nstate 901 1\n\
             Data\\Base.wz\t0:0000000a\n\
             Data\\Dir\\In.wz\t0:00000001\n\
             Data\\Map.wz\t0:0000000b\t1:0000000c:300\n\
             Data\\New.wz\t1:0000000e:50\n\
             Data\\Old.wz\t0:0000000f\n"
        );

        // The minor patch after it: a file rebuilt again, a file and a folder deleted, a
        // file written anew below that folder, a file written as it was, and a file no
        // patch had named, which is known from the first state on from here.
        let minor = patch(
            &[(r"Data\Map.wz", 0xc), ("Late.dll", 0x77)],
            vec![
                rebuilds(r"Data\Map.wz", Some(0xc), 0xd, 400),
                deletes(r"Data\Old.wz"),
                deletes(r"Data\Dir\"),
                creates(r"Data\Dir\Back.wz", 0x5, 9),
                creates(r"data\new.wz", 0xe, 50),
            ],
        );
        let learnt = table.learn(Step::Minor { version: 901, from: 1, to: 2 }, &minor).unwrap();
        assert_eq!(learnt, Learnt { to: State { version: 901, minor: 2 }, confirmed: 1 });
        let text = "client live\nstate 900 0\nstate 901 1\nstate 901 2\n\
             Data\\Base.wz\t0:0000000a\n\
             Data\\Dir\t2:-\n\
             Data\\Dir\\Back.wz\t2:00000005:9\n\
             Data\\Dir\\In.wz\t0:00000001\t2:-\n\
             Data\\Map.wz\t0:0000000b\t1:0000000c:300\t2:0000000d:400\n\
             Data\\New.wz\t1:0000000e:50\n\
             Data\\Old.wz\t0:0000000f\t2:-\n\
             Late.dll\t0:00000077\n";
        assert_eq!(table.text(), text);
        // What is written is read back as the same table.
        assert_eq!(Table::parse(text).unwrap(), table);
        assert_eq!(table.newest(), State { version: 901, minor: 2 });
        assert_eq!(table.at(r"Data\Dir\In.wz", 1), Some(Expect::File { crc: 0x1, len: None }));
        assert_eq!(table.at(r"Data\Dir\In.wz", 2), Some(Expect::Gone));

        // A second main patch follows the minors of the first, from whichever was the last.
        let next = patch(&[(r"Data\Map.wz", 0xd)], vec![rebuilds(r"Data\Map.wz", None, 0x1d, 500)]);
        let learnt = table.learn(Step::Main { from: 901, to: 903 }, &next).unwrap();
        assert_eq!(learnt, Learnt { to: State { version: 903, minor: 1 }, confirmed: 1 });
        assert_eq!(table.states.len(), 4);
        assert_eq!(table.at(r"Data\Map.wz", 3), Some(Expect::File { crc: 0x1d, len: Some(500) }));
    }

    #[test]
    fn patch_that_does_not_start_where_the_table_ends_is_not_added() {
        let table = after_main_patch();
        let nothing = patch(&[], vec![creates("a.wz", 1, 1)]);
        let (ends_at, state) = (table.newest(), |version, minor| State { version, minor });
        for (step, from) in [
            // A main patch from another version, behind the table or ahead of it.
            (Step::Main { from: 900, to: 901 }, state(900, 0)),
            (Step::Main { from: 902, to: 903 }, state(902, 0)),
            // A minor patch of another version, and one from another minor of this one.
            (Step::Minor { version: 900, from: 1, to: 2 }, state(900, 1)),
            (Step::Minor { version: 901, from: 2, to: 3 }, state(901, 2)),
        ] {
            let mut tried = table.clone();
            assert_eq!(tried.learn(step, &nothing), Err(Unfit::StartsElsewhere { from, ends_at }), "{step:?}");
            assert_eq!(tried, table, "{step:?}");
        }
        // No minor patch starts from the last minor of a version, which has no number.
        let mut begun = Table::beginning_at(Server::Live, state(900, 0));
        assert!(begun.learn(Step::Minor { version: 900, from: 0, to: 1 }, &nothing).is_err());
        // A minor patch may lead past the minor after the one it starts from.
        let mut jumped = table.clone();
        let learnt = jumped.learn(Step::Minor { version: 901, from: 1, to: 4 }, &nothing).unwrap();
        assert_eq!(learnt, Learnt { to: state(901, 4), confirmed: 0 });
    }

    #[test]
    fn patch_whose_files_are_not_what_the_table_has_is_not_added() {
        let mut table = after_main_patch();
        let step = Step::Minor { version: 901, from: 1, to: 2 };
        table.learn(step, &patch(&[], vec![deletes(r"Data\Old.wz")])).unwrap();
        let step = Step::Minor { version: 901, from: 2, to: 3 };
        // A file a patch has written, expected as another; a file that is gone, expected;
        // and a file no patch has written, expected as two different files.
        let gap = patch(
            &[(r"Data\Map.wz", 0xbad), (r"Data\Old.wz", 0xf), (r"data\base.wz", 0xbad), (r"Data\New.wz", 0xe)],
            vec![creates("a.wz", 1, 1)],
        );
        let mut tried = table.clone();
        let Err(Unfit::Contradicts(lines)) = tried.learn(step, &gap) else { panic!("the patch was added") };
        assert_eq!(
            lines,
            [
                r"Data\Base.wz: expected as two different files while no patch wrote it",
                r"Data\Map.wz at state 2: left as 0000000c, expected as 00000bad",
                r"Data\Old.wz at state 2: deleted, then expected",
            ]
        );
        assert_eq!(tried, table);
        // The checksum a rebuild names for the file it replaces counts as the table at the
        // front of the patch file does.
        let rebuilt = patch(&[], vec![rebuilds(r"Data\Map.wz", Some(0xbad), 0x2, 2)]);
        assert!(matches!(tried.learn(step, &rebuilt), Err(Unfit::Contradicts(lines)) if lines.len() == 1));
        // A main patch after a minor that the table has not had is found out the same way.
        let main = patch(&[(r"Data\Map.wz", 0xd)], vec![rebuilds(r"Data\Map.wz", None, 0x1d, 500)]);
        assert!(matches!(tried.learn(Step::Main { from: 901, to: 902 }, &main), Err(Unfit::Contradicts(_))));
        assert_eq!(tried, table);
    }

    #[test]
    fn built_in_tables_are_written_as_they_were_read() {
        for text in [LIVE, TEST] {
            let written = Table::parse(text).unwrap().text();
            // The files begin with two lines that say what wrote them.
            let read: String =
                text.lines().filter(|line| !line.starts_with('#')).map(|line| format!("{line}\n")).collect();
            assert!(written == read, "the table of {:?} is written as another text", written.lines().next());
        }
    }

    #[test]
    fn table_reaches_past_another_when_it_knows_a_newer_state_of_the_same_client() {
        let built_in = Table::built_in(Server::Live);
        let ends = built_in.newest();
        let mut grown = built_in.clone();
        assert!(!grown.reaches_past(built_in));
        let step = Step::Minor { version: ends.version, from: ends.minor, to: ends.minor + 1 };
        grown.learn(step, &patch(&[], vec![creates("a.wz", 1, 1)])).unwrap();
        assert!(grown.reaches_past(built_in) && !built_in.reaches_past(&grown));
        // The other client's table reaches past nothing of this one's.
        assert!(!Table::built_in(Server::Test).reaches_past(built_in));
    }

    #[test]
    fn sheet_of_what_a_patch_starts_from_has_checksums_and_no_lengths() {
        let originals: BTreeMap<String, u32> = [("Data/Map.wz".to_owned(), 7), ("MapleStory.exe".to_owned(), 9)].into();
        let sheet = Sheet::from_originals(State { version: 419, minor: 0 }, &originals);
        assert_eq!(sheet.source, Source::Server);
        assert_eq!(sheet.files[r"data\map.wz"], (r"Data\Map.wz".to_owned(), Expect::File { crc: 7, len: None }));
        assert_eq!(sheet.present(), 2);
    }
}
