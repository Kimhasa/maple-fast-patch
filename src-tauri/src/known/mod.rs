//! The list of known game files the app keeps for a client, and adds to from the patches
//! it applies.
//!
//! The diagnostic holds the files of a folder against a table of what Nexon's patches say
//! those files are, version by version. The tables that are built into it end at the
//! version that was the newest when the app was built, and of a patch that comes out
//! later they say nothing. But such a patch is on this PC, whole, when the app applies it,
//! and the engine has read it. So when a run has gone through, what its patch says is
//! added to the client's table ([`learn`]), which is kept in the client's data folder from
//! then on, and a diagnosis is handed that table ([`kept`]). Nothing is fetched for it.
//!
//! A table only ever grows by a patch that starts where the table ends. Any other leaves
//! it as it is, and the log says why.
//!
//! What is kept is what patch files say, and nothing else: no path, no name, nothing of
//! this PC.

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use mfp_check::known::{Says, State, Step, Table, Unfit};
use mfp_engine::plan::Plan;

use crate::records::write_whole;
use crate::state::{Site, Target};

/// The file a client's table is kept in, in the data folder of its site.
const KEPT: &str = "known-files.tsv";
/// What the file begins with: two lines for whoever opens it.
const KEPT_BY: &str = "# What the files of the client are after each patch: the list the app was built with, and\n\
                       # what the patches it has applied since say. Not to be changed by hand.\n";
/// The longest a kept table is read. The ones the app is built with are a tenth of a
/// megabyte; a file that is longer than this is not one the app wrote.
const KEPT_MOST: u64 = 16 << 20;

fn kept_at(site: &Site) -> PathBuf {
    site.data.join(KEPT)
}

/// The table kept for the client of `site`, where it is one to go by: it is read as a
/// table, is this client's, has its states in order, and reaches further than the table
/// the app was built with. Any other file is passed over: it was written by an app with an
/// older table, or is not what the app wrote. Only reads.
pub(crate) fn kept(site: &Site) -> Option<Table> {
    let path = kept_at(site);
    let short = std::fs::metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() <= KEPT_MOST);
    let table = Table::parse(&std::fs::read_to_string(path).ok().filter(|_| short)?).ok()?;
    let in_order = table.states.windows(2).all(|pair| pair[0].order() < pair[1].order());
    (in_order && table.reaches_past(Table::built_in(site.client.server))).then_some(table)
}

/// What became of a client's table when a patch had been applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Learning {
    /// The patch was added: the table now ends at this state, and was written.
    Grown(State),
    /// The table reaches as far as the patch leads already. Most patches are such: the
    /// table the app was built with knows them.
    Reached,
    /// The patch was not added, and why. The table is as it was.
    Not(String),
}

impl Learning {
    /// The line the log gets of it, where it gets one. No path is in it, and no name.
    pub(crate) fn line(&self) -> Option<String> {
        match self {
            Learning::Grown(to) => Some(format!("known files: the list now reaches {}", told(*to))),
            Learning::Reached => None,
            Learning::Not(why) => Some(format!("known files: not added to. {why}")),
        }
    }
}

/// A state as a line of the log names it, by the numbers the patch files count in:
/// `422.1`, and `421 (last minor)` for where a main patch starts from.
fn told(state: State) -> String {
    match state.minor {
        0 => format!("{} (last minor)", state.version),
        minor => format!("{}.{minor}", state.version),
    }
}

/// Which patch of its client `target` is: where it starts from and where it leads to, read
/// from the name its file is kept under on this PC, `00421to00422.patch` for a main patch
/// and `00421-minor-03to04.patch` for a minor one. That name is made from the address the
/// patch has on Nexon's server, which is what says which patch a file is. `None` for a name
/// that is neither, and for one that does not lead where `target` says it does.
fn step_of(target: &Target) -> Option<Step> {
    let numbers = |pair: &str| {
        let (from, to) = pair.split_once("to")?;
        Some((from.parse::<u32>().ok()?, to.parse::<u32>().ok()?)).filter(|(from, to)| from < to)
    };
    let stem = target.file_name.strip_suffix(".patch")?;
    match stem.split_once("-minor-") {
        Some((version, minors)) => {
            let (version, (from, to)) = (version.parse::<u32>().ok()?, numbers(minors)?);
            let leads_there = (target.version, target.minor) == (version, Some(to)) && from >= 1;
            leads_there.then_some(Step::Minor { version, from, to })
        }
        None => {
            let (from, to) = numbers(stem)?;
            ((target.version, target.minor) == (to, None)).then_some(Step::Main { from, to })
        }
    }
}

/// Adds what a patch says to the table kept for the client of `site`, and writes the table.
/// `patch` is the patch a run has just applied, where it is one of the client's own, and
/// `plan` what the engine read from its file.
///
/// The table that is added to is the kept one, or else the one the app was built with. The
/// patch is added where it leads past what the table knows and starts where the table
/// ends, by the rules the tables are made by (see [`Table::learn`]): a patch of another
/// version or minor, and one whose files are not what the table has at its end, would
/// leave a gap, and is not added. Nor is a main patch that names no file the table knows:
/// it does not say which minor it starts from, and nothing would show that it starts where
/// the table ends. A patch that leads past the version or the minor next to the table's
/// end is added like any other: what it says of the state it leads to is whole.
///
/// The table is written whole under another name and then moved into its place, so that
/// what is there is a whole table whenever the app is cut off. A file that was there and
/// is of no use (see [`kept`]) is gone afterwards, replaced or removed.
pub(crate) fn learn(site: &Site, patch: Option<&Target>, plan: &Plan) -> Learning {
    let not = |why: &str| Learning::Not(why.to_owned());
    // A made-up server's patches are no word of Nexon's on the game's files.
    if site.patch_files_stood_in() {
        return not("the patch files are not from Nexon's server");
    }
    let Some(step) = patch.and_then(step_of) else { return not("it is not known where the patch leads") };
    let kept = kept(site);
    if kept.is_none() {
        let _ = std::fs::remove_file(kept_at(site));
    }
    let mut table = kept.unwrap_or_else(|| Table::built_in(site.client.server).clone());
    let ends_at = table.newest();
    if step.to().order() <= ends_at.order() {
        return Learning::Reached;
    }
    match table.learn(step, &Says::of(plan)) {
        Err(Unfit::StartsElsewhere { from, ends_at }) => {
            Learning::Not(format!("the patch starts from {}, and the list ends at {}", told(from), told(ends_at)))
        }
        Err(Unfit::Contradicts(files)) => Learning::Not(format!(
            "{} file(s) the patch starts from are not what the list has at {}",
            files.len(),
            told(ends_at)
        )),
        Ok(learnt) if matches!(step, Step::Main { .. }) && learnt.confirmed == 0 => {
            not("the patch names no file it starts from that the list knows")
        }
        Ok(learnt) => {
            let text = format!("{KEPT_BY}{}", table.text());
            match std::fs::create_dir_all(&site.data).and_then(|()| write_whole(&kept_at(site), &text)) {
                Ok(()) => Learning::Grown(learnt.to),
                // The kind of error it was, and none of its words: those may hold a path.
                Err(err) => Learning::Not(format!("the list could not be written ({:?})", err.kind())),
            }
        }
    }
}
