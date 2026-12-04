//! Builds made-up installs and patch files for the tests, with the expected result worked
//! out separately from the engine.
#![allow(dead_code)]

mod builder;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use mfp_engine::container::PatchFile;
use mfp_engine::plan::{self, Layout};
use mfp_engine::preflight::{LOCK_FILE_NAME, Programs, SPACE_MARGIN, WORK_DIR_NAME};
use mfp_engine::{Error, Event, Options, Outcome, Source, Stage, immediate, run_for, stage};

/// Never set: a run that is not asked to pause.
pub static GO: AtomicBool = AtomicBool::new(false);

/// The two layouts a patch file comes in.
pub const LAYOUTS: [Layout; 2] = [Layout::Table, Layout::PerEntry];

/// The programs of the two clients that can be installed side by side. The tests are the
/// caller here, and the caller is who knows the games by name. The made-up installs are the
/// live client's unless a test says otherwise.
pub const LIVE: Programs = Programs { game: "MapleStory.exe", launcher: "GameLauncher.exe" };
pub const TEST: Programs = Programs { game: "MapleStoryT.exe", launcher: "GameLauncherT.exe" };

/// Runs a patch on the made-up install of the live client, which is the one nearly every
/// test has.
pub fn run(options: &Options, stop: &AtomicBool, on_event: &mut (dyn FnMut(Event) + Send)) -> Result<Outcome, Error> {
    run_for(&LIVE, options, stop, on_event)
}

/// A run of the patch file `patch` on `install`: the safe way, the drive read as the engine
/// sees fit.
pub fn options(install: &Path, patch: &Path) -> Options {
    Options {
        install_dir: install.to_path_buf(),
        source: Source::File(patch.to_path_buf()),
        immediate: false,
        storage: Default::default(),
    }
}

/// Where the file that a patch calls `name` is under `root`.
pub fn on_disk(root: &Path, name: &str) -> PathBuf {
    root.join(name.replace('\\', "/"))
}

/// Every file below `dir`, by its name relative to `dir` with `\` separators.
pub fn files_under(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(next) = todo.pop() {
        let Ok(children) = fs::read_dir(&next) else { continue };
        for child in children.flatten() {
            let path = child.path();
            if path.is_dir() {
                todo.push(path);
            } else {
                let name = path.strip_prefix(dir).unwrap().to_string_lossy().replace('/', "\\");
                found.insert(name, fs::read(&path).unwrap());
            }
        }
    }
    found
}

// Not every test uses every one of these.
#[allow(unused_imports)]
pub use builder::{Op, PatchBuilder, Rng, copy, with_header, wrap};

/// A made-up install, a patch for it, and what the install must look like afterwards.
pub struct World {
    _temp: tempfile::TempDir,
    pub install: PathBuf,
    pub patch: PathBuf,
    /// Every file of the install before the patch.
    pub before: BTreeMap<String, Vec<u8>>,
    /// Every file the install must hold after the patch. Files missing here must be gone.
    pub after: BTreeMap<String, Vec<u8>>,
    /// Folders the patch creates.
    pub new_dirs: Vec<String>,
}

impl World {
    /// Makes an install of a handful of files and a patch that rebuilds, replaces, creates
    /// and deletes among them, all chosen from `seed`.
    pub fn random(seed: u64, layout: Layout) -> World {
        World::random_for(&LIVE, seed, layout)
    }

    /// [`World::random`] with the install folder of the client whose programs are `programs`.
    pub fn random_for(programs: &Programs, seed: u64, layout: Layout) -> World {
        let mut rng = Rng::new(seed);
        let temp = tempfile::tempdir().unwrap();
        let install = temp.path().join("Maple");

        let mut before = BTreeMap::new();
        before.insert(programs.game.to_owned(), rng.bytes(4096));
        let count = 4 + rng.below(5);
        for i in 0..count {
            // Mostly small files, with a few that span several of the engine's 1 MiB buffers.
            let len = if rng.chance(25) { (1 << 20) + rng.below(2 << 20) } else { rng.below(200_000) };
            before.insert(format!("Data\\Dir{}\\File_{i:03}.wz", rng.below(3)), rng.bytes(len));
        }
        for (name, contents) in &before {
            let path = on_disk(&install, name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }

        let names: Vec<String> = before.keys().filter(|name| name.starts_with("Data")).cloned().collect();
        let mut builder = PatchBuilder::new(layout);
        let mut after = before.clone();
        let mut new_dirs = Vec::new();
        let mut taken = std::collections::BTreeSet::new();

        // Rebuild some files out of pieces of the originals, filler, and new data.
        for name in &names {
            if !rng.chance(60) {
                continue;
            }
            taken.insert(name.clone());
            let old = &before[name];
            let (mut ops, mut new) = (Vec::new(), Vec::new());
            for _ in 0..1 + rng.below(12) {
                match rng.below(3) {
                    0 => {
                        let from = match layout {
                            Layout::Table => names[rng.below(names.len())].clone(),
                            Layout::PerEntry => name.clone(),
                        };
                        let source = &before[&from];
                        if source.is_empty() {
                            continue;
                        }
                        let start = rng.below(source.len());
                        let len = 1 + rng.below(source.len() - start);
                        new.extend(&source[start..start + len]);
                        builder.original(&from, source);
                        ops.push(Op::Copy(from, start as u32, len as u32));
                    }
                    1 => {
                        let len = if rng.chance(15) { 1 + rng.below(0xF_FFFF) } else { 1 + rng.below(5000) };
                        let byte = rng.next() as u8;
                        new.resize(new.len() + len, byte);
                        ops.push(Op::Fill(byte, len as u32));
                    }
                    _ => {
                        let len = if rng.chance(10) { 1 + rng.below(1_500_000) } else { 1 + rng.below(40_000) };
                        let data = rng.bytes(len);
                        new.extend(&data);
                        ops.push(Op::Literal(data));
                    }
                }
            }
            builder.original(name, old);
            builder.rebuild(name, old, &new, &ops);
            after.insert(name.clone(), new);
        }

        // Replace one file whole, delete one, and add new ones in old and new folders.
        let free: Vec<&String> = names.iter().filter(|name| !taken.contains(*name)).collect();
        if let Some(name) = free.first() {
            let len = rng.below(300_000);
            let contents = rng.bytes(len);
            builder.create(name, &contents);
            if !contents.is_empty() {
                after.insert((*name).clone(), contents);
            }
        }
        if let Some(name) = free.get(1) {
            builder.delete(name);
            after.remove(*name);
        }
        builder.create_dir("Data\\Fresh\\Deep");
        new_dirs.push("Data\\Fresh\\Deep".to_owned());
        for i in 0..1 + rng.below(3) {
            let name = format!("Data\\{}\\Added_{i:03}.wz", if rng.chance(50) { "Fresh" } else { "Dir0" });
            let len = 1 + rng.below(100_000);
            let contents = rng.bytes(len);
            builder.create(&name, &contents);
            after.insert(name, contents);
        }

        let patch = temp.path().join("made-up.patch");
        builder.write(&patch);
        World { _temp: temp, install, patch, before, after, new_dirs }
    }

    /// A run of this patch on this install, the safe way.
    pub fn options(&self) -> Options {
        options(&self.install, &self.patch)
    }

    /// Fails unless the install holds exactly the files in `expected`, byte for byte, and
    /// nothing of the patch run is left lying around.
    pub fn assert_holds(&self, expected: &BTreeMap<String, Vec<u8>>, what: &str) {
        for (name, contents) in expected {
            let found = fs::read(on_disk(&self.install, name)).unwrap_or_else(|e| panic!("{what}: {name}: {e}"));
            assert!(found == *contents, "{what}: {name} has the wrong contents ({} bytes)", found.len());
        }
        for name in self.before.keys().chain(self.after.keys()) {
            if !expected.contains_key(name) {
                assert!(!on_disk(&self.install, name).exists(), "{what}: {name} should not exist");
            }
        }
        assert!(!self.install.join(LOCK_FILE_NAME).exists(), "{what}: lock file left behind");
    }

    pub fn assert_patched(&self, what: &str) {
        self.assert_holds(&self.after, what);
        for dir in &self.new_dirs {
            assert!(on_disk(&self.install, dir).is_dir(), "{what}: folder {dir} was not created");
        }
        assert!(!self.install.join(WORK_DIR_NAME).exists(), "{what}: work folder left behind");
    }

    pub fn assert_untouched(&self, what: &str) {
        self.assert_holds(&self.before, what);
        for dir in &self.new_dirs {
            let top = dir.split('\\').take(2).collect::<Vec<_>>().join("\\");
            assert!(!on_disk(&self.install, &top).exists(), "{what}: folder {top} was left behind");
        }
    }

    /// The files the patch leaves new in the install folder: those that are there after it
    /// and are not what they were before.
    pub fn new_files(&self) -> BTreeSet<String> {
        let new =
            |(name, contents): (&String, &Vec<u8>)| (self.before.get(name) != Some(contents)).then(|| name.clone());
        self.after.iter().filter_map(new).collect()
    }

    /// Fails unless `placed`, the files that the runs of this patch named as placed, however
    /// many runs it took, are the new files of the install folder, each of them named once.
    pub fn assert_named_once(&self, placed: &[String], what: &str) {
        let named: BTreeSet<String> = placed.iter().cloned().collect();
        assert_eq!(named.len(), placed.len(), "{what}: a file was named as placed more than once: {placed:?}");
        assert_eq!(named, self.new_files(), "{what}: the files named as placed are not the new files of the folder");
    }
}

/// Whether `event` is a moment of its own, for a test that pauses or ends a run at each
/// moment in turn. A figure of a file ([`Event::FileProgress`]) is not: it is told in the
/// same breath as the `File` or the `Progress` next to it, and a run stopped at it stops
/// where it would at that one. Counted, it would only make such a test run longer.
pub fn moment(event: &Event) -> bool {
    !matches!(event, Event::FileProgress { .. })
}

/// A file that a step built, or found in place, as its figures told of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Told {
    pub stage: Stage,
    pub name: String,
    /// The last figures: bytes done, and the whole length.
    pub done: u64,
    pub total: u64,
    /// How many figures came, the first at zero among them.
    pub figures: usize,
}

/// Where a run is in what it says of one file, as far as the order of the figures goes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Said {
    #[default]
    Other,
    /// A `File` in a step that builds.
    Named,
    /// The first figure of the file named, at zero.
    Started,
    /// A later figure of it.
    Grew,
    /// A `Progress` in a step that builds.
    Counted,
}

/// The file a step that builds named last: its name, its last figures, done and whole
/// length, and how many figures it has had.
struct Current {
    name: String,
    figures: Option<(u64, u64)>,
    count: usize,
}

/// Watches what a run says of each file it builds ([`Event::FileProgress`]) and fails at
/// the first figure that is not exact: one that is not the file's own, goes down, has a
/// length other than the patch gives, or comes where it does not belong. The lengths are
/// taken from the `Plan` the run hands on.
///
/// What is checked, at every event:
/// - figures come only in `Trial` and `Rebuild`, and only for the file the last `File`
///   named: the first right after it, at zero and the file's length; every later one right
///   before a `Progress`, which grows by exactly what the figure grew by;
/// - a `File` in those steps is followed by its first figure, or by `Placed` where the
///   immediate way puts that file in place, and then has none;
/// - a `Kept` has no figures, and the `Progress` after it grows by its size;
/// - for one file `done` never goes down and `total` never changes, and a file is at
///   `done` equal to `total` when the next is named or the step ends.
#[derive(Default)]
pub struct Figures {
    lengths: BTreeMap<String, u64>,
    stage: Option<Stage>,
    said: Said,
    /// The file the last `File` of a step that builds named.
    current: Option<Current>,
    /// What the step's next `Progress` has to grow by, where that is known.
    owed: Option<u64>,
    /// Where the step's `Progress` stands.
    counted: u64,
    /// Every file that had figures, in the order they came.
    pub told: Vec<Told>,
    /// Every file that was kept, with the step it was kept in.
    pub kept: Vec<(Stage, String)>,
}

impl Figures {
    pub fn see(&mut self, event: &Event) {
        let builds = matches!(self.stage, Some(Stage::Trial | Stage::Rebuild));
        let said = std::mem::take(&mut self.said);
        let file = || self.current.as_ref().map(|current| current.name.clone());
        match said {
            Said::Named => assert!(
                matches!(event, Event::FileProgress { done: 0, .. } | Event::Placed { .. }),
                "{:?} named in {:?} and then {}",
                file(),
                self.stage,
                kind(event)
            ),
            Said::Started => {
                assert!(matches!(event, Event::FileProgress { .. }), "{:?}: first figure, then {}", file(), kind(event))
            }
            Said::Grew => {
                assert!(matches!(event, Event::Progress { .. }), "{:?}: a figure, then {}", file(), kind(event))
            }
            Said::Other | Said::Counted => {}
        }
        match event {
            Event::Plan(plan) => {
                self.lengths = plan.entries.iter().map(|entry| (entry.name.clone(), entry.new_len())).collect();
            }
            Event::Stage(stage) => {
                self.leave();
                (self.stage, self.owed, self.counted) = (Some(*stage), None, 0);
            }
            Event::File(name) if builds => {
                self.leave();
                self.current = Some(Current { name: name.clone(), figures: None, count: 0 });
                self.said = Said::Named;
            }
            Event::FileProgress { done, total } => {
                assert!(builds, "figures of a file in {:?}", self.stage);
                let Current { name, figures, count } =
                    self.current.as_mut().expect("figures before any file was named");
                *count += 1;
                match figures {
                    None => {
                        assert_eq!(said, Said::Named, "{name}: a first figure that does not follow its name");
                        assert_eq!(*done, 0, "{name}: the first figure is not at zero");
                        assert_eq!(Some(total), self.lengths.get(name.as_str()), "{name}: not the patch's length");
                        *figures = Some((0, *total));
                        self.said = Said::Started;
                    }
                    Some((was, of)) => {
                        assert!(matches!(said, Said::Started | Said::Counted), "{name}: a figure after {said:?}");
                        assert_eq!(total, of, "{name}: the length changed");
                        assert!(*done >= *was, "{name}: went from {was} to {done}");
                        assert!(*done <= *total, "{name}: {done} passed its length {total}");
                        self.owed = Some(*done - *was);
                        *was = *done;
                        self.said = Said::Grew;
                    }
                }
            }
            Event::Kept { name, bytes } if builds => {
                assert!(self.owed.is_none(), "{name} kept while a figure waits for its count");
                self.kept.push((self.stage.unwrap(), name.clone()));
                self.owed = Some(*bytes);
            }
            Event::Progress { done, .. } if builds => {
                assert!(*done >= self.counted, "the step went from {} to {done}", self.counted);
                if let Some(owed) = self.owed.take() {
                    assert_eq!(*done - self.counted, owed, "{:?}: the step grew by another figure", file());
                }
                self.counted = *done;
                self.said = Said::Counted;
            }
            _ => {}
        }
    }

    /// The file named last is left behind: it has to be through.
    fn leave(&mut self) {
        if let Some(told) = self.take_current() {
            assert_eq!(told.done, told.total, "{} was left at {} of {}", told.name, told.done, told.total);
            self.told.push(told);
        }
    }

    fn take_current(&mut self) -> Option<Told> {
        let Current { name, figures, count } = self.current.take()?;
        let (done, total) = figures?;
        Some(Told { stage: self.stage.unwrap(), name, done, total, figures: count })
    }

    /// For a run that went through: the last file has to be through as well.
    pub fn finish(mut self) -> Figures {
        self.leave();
        self
    }

    /// For a run that was paused or failed. The file it was building, if any, is given
    /// apart, as far as it got.
    pub fn cut_short(mut self) -> (Figures, Option<Told>) {
        let last = self.take_current();
        (self, last)
    }

    /// The files of `stage` that had figures, by name, in the order they came.
    pub fn names(&self, stage: Stage) -> Vec<String> {
        self.told.iter().filter(|told| told.stage == stage).map(|told| told.name.clone()).collect()
    }
}

/// What kind of event this is, without what it carries: a plan can be long.
fn kind(event: &Event) -> String {
    format!("{event:?}").split([' ', '(', '{']).next().unwrap_or_default().to_owned()
}

/// Adds the name of a file to `placed` when `event` says that it has taken its place.
pub fn note_placed(placed: &mut Vec<String>, event: Event) {
    if let Event::Placed { name } = event {
        placed.push(name);
    }
}

/// Bytes of all files under `dir`.
pub fn tree_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut todo = vec![dir.to_path_buf()];
    while let Some(next) = todo.pop() {
        let Ok(children) = fs::read_dir(&next) else { continue };
        for child in children.flatten() {
            // Asked of the file itself: the size a folder lists for a file that is being
            // written lags behind. A file that is gone by now was just moved.
            match fs::metadata(child.path()) {
                Ok(meta) if meta.is_dir() => todo.push(child.path()),
                Ok(meta) => total += meta.len(),
                Err(_) => {}
            }
        }
    }
    total
}

/// What a made-up drive has beyond the least the immediate way needs and the margin: room
/// for the few small files a run keeps in its work folder (which patch it is, the marker,
/// the journal). Far less than any file of the installs used here.
pub const ALLOWANCE: u64 = 16 << 10;

/// A made-up drive that holds one install folder and nothing else. What is free on it is
/// its size less everything in that folder, work folder included.
pub struct Drive {
    pub size: u64,
    pub install: PathBuf,
}

impl Drive {
    /// A drive on which `install` has `room` bytes left, the margin and the allowance on top.
    pub fn with_room(install: &Path, room: u64) -> Drive {
        Drive { size: tree_size(install) + room + SPACE_MARGIN + ALLOWANCE, install: install.to_path_buf() }
    }

    /// A drive with exactly the room the immediate way needs to put `patch` on `install`.
    pub fn tight(install: &Path, patch: &Path) -> Drive {
        Drive::with_room(install, least_room(install, patch))
    }

    pub fn free(&self) -> u64 {
        self.size.saturating_sub(tree_size(&self.install))
    }

    /// The most the install folder may hold if the margin is to stay free.
    pub fn limit(&self) -> u64 {
        self.size - SPACE_MARGIN
    }
}

/// The least room the immediate way needs to patch `install` as it is, nothing built yet.
pub fn least_room(install: &Path, patch: &Path) -> u64 {
    let patch = PatchFile::open(patch).unwrap();
    let plan = plan::scan(&patch, &GO).unwrap();
    let checked = stage::check_originals(&plan, install, &GO, &|_, _| {}).unwrap();
    immediate::space_needed(&plan, &checked, &BTreeSet::new(), install)
}
