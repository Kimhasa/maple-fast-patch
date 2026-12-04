//! A run that failed, as the text a tester can copy and send: whose run it was, the step it
//! failed at, why, which versions it went between, what it left of the install folder, and
//! which files the failure names.
//!
//! The text is laid out as the report of the PC check is (see `mfp_check::report`). Its first
//! line names the app, its version and the moment. Under it stand groups, each under a heading
//! in brackets and after an empty line, and a group with nothing in it is left out. A row has
//! its name at the left and what is said of it from one column on, where a letter of Korean
//! takes two columns.
//!
//! It is made to be passed on, so it names nothing of this PC. A path into the install folder
//! is written from that folder on, a path anywhere else is left out or masked as the log masks
//! it, and what the system said of the failure in its own words is not in it at all.

#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::path::{Component, Path};

use mfp_check::units::korean_time;
use mfp_engine::apply::Leftover;
use mfp_engine::preflight::Problem;
use mfp_engine::{Error, Event, Stage};
use mfp_kms::Server;
use tauri::State;

use crate::log::{path_within, scrubbed, within_folder};
use crate::measure::STEPS;
use crate::state::{Patcher, Site};
use crate::wording::APP_NAME;

/// The column what is said of a row begins at, counted from nought: the one the check's report
/// has.
const VALUES_AT: usize = 18;
/// The most files the text lists. Those that are left out are counted.
const FILES_LISTED: usize = 500;
/// What is said of what cannot be told.
const UNKNOWN: &str = "확인 불가";

/// What a run has gone through so far that tells what it can have done to the install folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Traces {
    /// The run's apply has begun: the step that changes the folder, under a record that lets
    /// the change be undone.
    pub(crate) applying: bool,
    /// What the run found of an apply that was cut off before it, and put back, as it began.
    pub(crate) restored: Option<Leftover>,
    /// Game files the run has put in place for good, ahead of its apply.
    pub(crate) placed: usize,
}

impl Traces {
    /// Takes in what the engine said of the run.
    pub(crate) fn heard(&mut self, event: &Event) {
        match event {
            Event::Stage(stage) => self.applying |= *stage == Stage::Apply,
            Event::Restored(leftover) => self.restored = Some(*leftover),
            Event::Placed { .. } => self.placed += 1,
            _ => {}
        }
    }
}

/// What a run that failed left the install folder as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Folder {
    /// The run changed none of the game's files.
    Unchanged,
    /// What the run changed was put back as it had been: its own apply, which failed, or an
    /// apply that was cut off before the run, which the run found and undid as it began.
    PutBack,
    /// The run's apply failed and could not be undone. It is still to be.
    NotPutBack,
    /// The folder is partly the old version and partly the new one: the immediate way put
    /// new files in place for good, in this run or in one before it.
    PartlyNew,
    /// None of these is known for certain.
    Unknown,
}

impl Folder {
    fn word(self) -> &'static str {
        match self {
            Folder::Unchanged => "변경 없음",
            Folder::PutBack => "복구 완료",
            Folder::NotPutBack => "복구 실패",
            Folder::PartlyNew => "일부 반영",
            Folder::Unknown => UNKNOWN,
        }
    }
}

/// What a run that went through `traces` and failed left the install folder as, by those, by
/// whether the folder was partly new as the run began (`began_half_patched`), and by what the
/// engine says of the folder now that the run has ended: that a run left it partly new
/// (`half_patched`, see [`mfp_engine::run::half_patched`]), and that an apply was cut off in
/// it and is still to be undone (`cut_off`, see [`mfp_engine::run::cut_off`]).
///
/// That is all the engine's own word. The safe way changes none of the game's files before its
/// apply. An apply that fails is undone, so one that is still to be undone after the run is
/// one that could not be. The immediate way puts files in place for good, and marks the folder
/// as partly new just before it places its first file: the mark alone does not say that a file
/// went in. What none of this tells is not told.
pub(crate) fn folder_left(traces: &Traces, began_half_patched: bool, half_patched: bool, cut_off: bool) -> Folder {
    if cut_off {
        // An apply that this run did not begin is not what this run did to the folder.
        return if traces.applying { Folder::NotPutBack } else { Folder::Unknown };
    }
    // A run that found the folder whole, marked it, and placed nothing changed none of its
    // files.
    if half_patched && (began_half_patched || traces.placed > 0) {
        return Folder::PartlyNew;
    }
    match traces.restored {
        // Files went in for good, and nothing says that the folder is partly new.
        _ if traces.placed > 0 => Folder::Unknown,
        // Put back without its record, and not found to be the version before the patch.
        Some(Leftover::PutBack) => Folder::Unknown,
        Some(Leftover::RolledBack | Leftover::Restored) => Folder::PutBack,
        _ if traces.applying => Folder::PutBack,
        _ => Folder::Unchanged,
    }
}

/// What is said of a run that failed, or that was turned down once it had begun.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failed {
    /// Whose run it was.
    pub(crate) server: Server,
    /// The step the run was at when it failed, as the screen showed it. `None` for a run that
    /// failed before its first step: the screen named none.
    pub(crate) step: Option<Stage>,
    /// Why it failed, as the screen says it; see [`cause`].
    pub(crate) cause: String,
    /// The version the folder was at as the run began, and the one the patch leads to, as the
    /// screen writes a version. `None` where that is not known.
    pub(crate) from: Option<String>,
    pub(crate) to: Option<String>,
    /// The run went the immediate way.
    pub(crate) immediate: bool,
    pub(crate) folder: Folder,
    /// The files the failure names; see [`files_named`].
    pub(crate) files: Vec<String>,
}

/// What a run that failed as `failed` says, as text to copy, written at `at` (seconds since
/// 1970) by this app at `version`.
pub(crate) fn text(version: &str, at: u64, failed: &Failed) -> String {
    let mut lines = vec![format!("{APP_NAME} {version} · {}", korean_time(at))];
    let step = failed.step.and_then(|step| STEPS.iter().find(|(of, _)| *of == step)).map(|(_, name)| *name);
    let known = |version: &Option<String>| version.clone().unwrap_or_else(|| UNKNOWN.to_owned());
    let client = match failed.server {
        Server::Live => "본섭",
        Server::Test => "테섭",
    };
    let way = if failed.immediate { "즉시 패치" } else { "일반 패치" };
    let rows = [
        Some(("서버", client.to_owned())),
        step.map(|step| ("단계", step.to_owned())),
        Some(("원인", failed.cause.clone())),
        Some(("현재 버전", known(&failed.from))),
        Some(("대상 버전", known(&failed.to))),
        Some(("패치 방식", way.to_owned())),
        Some(("폴더 상태", failed.folder.word().to_owned())),
    ];
    group(&mut lines, "패치 오류", rows.into_iter().flatten().map(|(name, said)| row(name, &said)).collect());
    let mut files: Vec<String> = failed.files.iter().take(FILES_LISTED).cloned().collect();
    if failed.files.len() > FILES_LISTED {
        files.push(format!("외 {}개", failed.files.len() - FILES_LISTED));
    }
    group(&mut lines, "관련 파일", files);
    lines.join("\n")
}

/// Why a run failed, as the screen says it, from `message`: what
/// [`describe_run_error`](crate::wording::describe_run_error) says of the failure. Its first
/// line is what the dialog of a run that was turned down is headed by, and what the dialog of
/// a run that failed says under its headline. A path into the install folder `install` is
/// written from that folder on, and anything else of this PC masked as the log masks it.
pub(crate) fn cause(message: &str, install: &Path) -> String {
    scrubbed(&within_folder(message.lines().next().unwrap_or_default(), install))
}

/// Every file `err` names, each once and in the order named, as a path from the install folder
/// `install` on. A path that does not lead into that folder is left out: it is no file of the
/// game, and would say where something lies on this PC. What the system said of a file it
/// could not work on is the system's own wording, and is left out too; the file is not.
pub(crate) fn files_named(err: &Error, install: &Path) -> Vec<String> {
    let in_folder = |path: &Path| path_within(&path.to_string_lossy(), install);
    let named: Vec<Option<String>> = match err {
        Error::OriginalMismatch(names) => names.iter().map(|name| of_patch(name)).collect(),
        Error::NewFileMismatch(name) | Error::UnsafePath(name) => vec![of_patch(name)],
        // What the system would not do, with the file it was to be done to after it.
        Error::Io { what, .. } => vec![path_within(what, install)],
        Error::Blocked(problems) => problems
            .iter()
            .flat_map(|problem| match problem {
                Problem::FilesLocked { files } => files.iter().map(|file| in_folder(file)).collect(),
                Problem::OutsideInstall { dir } => vec![in_folder(dir)],
                Problem::NotAnInstallDir { missing, .. } => vec![of_patch(missing)],
                _ => Vec::new(),
            })
            .collect(),
        _ => Vec::new(),
    };
    let mut seen = HashSet::new();
    named
        .into_iter()
        .flatten()
        .map(|name| scrubbed(&name))
        .filter(|name| !name.trim().is_empty() && seen.insert(name.clone()))
        .collect()
}

/// A name as a patch gives it, which is a path from the install folder on. One that begins at
/// a drive or at a separator would be a place elsewhere on this PC, and is no such path.
fn of_patch(name: &str) -> Option<String> {
    let path = Path::new(name);
    let elsewhere = path.has_root() || matches!(path.components().next(), Some(Component::Prefix(_)));
    (!elsewhere).then(|| name.to_owned())
}

/// A row: its name, and from [`VALUES_AT`] on what is said of it.
fn row(name: &str, said: &str) -> String {
    format!("{name}{}{said}", " ".repeat(VALUES_AT.saturating_sub(width(name))))
}

/// Adds a group to the lines of the text: an empty line, its heading, and its lines. A group
/// without a line is left out.
fn group(lines: &mut Vec<String>, title: &str, rows: Vec<String>) {
    if rows.is_empty() {
        return;
    }
    lines.push(String::new());
    lines.push(format!("[{title}]"));
    lines.extend(rows);
}

/// How many columns a text takes, where every letter is as wide as the next but for those of
/// Korean, Chinese and Japanese, which take two: as the check's report counts them.
fn width(text: &str) -> usize {
    text.chars().map(columns).sum()
}

fn columns(letter: char) -> usize {
    match letter as u32 {
        0x1100..=0x115F
        | 0x2E80..=0x303E
        | 0x3041..=0x33FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xA960..=0xA97F
        | 0xAC00..=0xD7A3
        | 0xF900..=0xFAFF
        | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6 => 2,
        _ => 1,
    }
}

/// Keeps the text of the run of `site` that last ended, with the number of its failure, in the
/// place of what was kept before: `None` for a run that ended any other way.
pub(crate) fn keep(site: &Site, failed: Option<(u64, String)>) {
    *site.failed.lock().unwrap() = failed;
}

/// The text of the run of `site` that failed as the failure numbered `id`. `None` where that is
/// not the run of the site that last ended: the page knows a failure by its number, and is
/// given the text of no other.
pub(crate) fn kept(site: &Site, id: u64) -> Option<String> {
    site.failed.lock().unwrap().as_ref().filter(|(of, _)| *of == id).map(|(_, text)| text.clone())
}

/// How the run of the client the page calls `server` went that failed as the failure the page
/// knows by `id`, as text for the clipboard; see [`text`].
#[tauri::command]
pub(crate) fn failure_report(patcher: State<Patcher>, server: String, id: u64) -> Option<String> {
    kept(patcher.site_named(&server)?, id)
}
