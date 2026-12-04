//! Writes down what the files of a client are after each of a row of patches, for the
//! diagnostic program (`mfp-check`) to hold a folder against.
//!
//!     cargo run --release -p mfp-tools --bin known_files -- <out-file> --server live|test <patch-file>...
//!
//! The patch files are given in the order they were published, a main patch first:
//! `00420to00421.patch 01to02.patch 02to03.patch 03to04.patch` is the live client from the
//! last minor of 1.2.420 to 1.2.421 (4). A file named `<from>to<to>.patch` with five-digit
//! numbers is a main patch, and any other name is the next minor patch of the version before
//! it. A second main patch may follow the minors of the first.
//!
//! A patch says of every file it writes what the new file's checksum and length are, and of
//! every file it starts from what its checksum was. Both are kept. A file no patch in the
//! row names is not in the table: nothing is known of it.
//!
//! Reads only the patch files. What a patch adds to a table, and when it does not fit one,
//! is `mfp-check`'s to say (`Table::learn` in `crates\check\src\known.rs`): the app grows
//! the table it keeps by the same code, a patch at a time. That file also says what the
//! lines of a table mean, and reads one back.

use std::path::{Path, PathBuf};

use mfp_check::known::{Expect, Says, Step, Table, Unfit};
use mfp_tools::clients;

fn main() -> std::process::ExitCode {
    mfp_tools::end(run())
}

/// What a table begins with: two lines that say what wrote it.
const WRITTEN_BY: &str = "# What the files of a client are after each patch. Written by the known_files program of\n\
                          # mfp-tools from Nexon's patch files; not to be changed by hand.\n";

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let server = clients::take_server(&mut args)?;
    let mut args = args.into_iter();
    let out = PathBuf::from(args.next().ok_or("missing the file to write the table to")?);
    let patches: Vec<PathBuf> = args.map(PathBuf::from).collect();
    if patches.is_empty() {
        return Err("missing patch files".into());
    }

    let mut table: Option<Table> = None;
    for path in &patches {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let step = match (main_versions(path), table.as_ref().map(Table::newest)) {
            (Some((from, to)), _) => Step::Main { from, to },
            (None, Some(last)) if last.minor >= 1 => {
                Step::Minor { version: last.version, from: last.minor, to: last.minor + 1 }
            }
            (None, _) => return Err(format!("{name} is a minor patch, and no main patch comes before it").into()),
        };
        // The first patch is where the table begins: at the state it starts from.
        let table = table.get_or_insert_with(|| Table::beginning_at(server, step.from()));
        if let Step::Main { from, .. } = step
            && table.newest().version != from
        {
            return Err(starts_elsewhere(&name, from, table.newest().version).into());
        }
        let (_, plan) = mfp_tools::read_patch(path)?;
        match table.learn(step, &Says::of(&plan)) {
            Ok(learnt) => println!(
                "{name}: to {}.{} with {} files it starts from and {} entries",
                learnt.to.version,
                learnt.to.minor,
                plan.originals.len(),
                plan.entries.len()
            ),
            Err(Unfit::StartsElsewhere { from, ends_at }) => {
                return Err(starts_elsewhere(&name, from.version, ends_at.version).into());
            }
            Err(Unfit::Contradicts(broken)) => {
                for line in broken.iter().take(20) {
                    println!("  does not follow: {line}");
                }
                return Err(format!(
                    "{} files are not what the patch before left them as: the row of patches has a gap",
                    broken.len()
                )
                .into());
            }
        }
    }

    let table = table.expect("there is a patch, and a table of it");
    std::fs::write(&out, format!("{WRITTEN_BY}{}", table.text()))?;
    summarise(&table);
    println!("written: {}", mfp_tools::shown(&out.display().to_string()));
    Ok(())
}

/// That the patch file `name` starts from main version `from`, where the patches before it
/// lead to `led_to`.
fn starts_elsewhere(name: &str, from: u32, led_to: u32) -> String {
    format!("{name} starts from {from}, and the patches before it lead to {led_to}")
}

/// The main versions a patch file leads from and to, read from a name such as
/// `00421to00422.patch`. `None` for the name of a minor patch.
fn main_versions(file: &Path) -> Option<(u32, u32)> {
    let name = file.file_stem()?.to_str()?;
    let (from, to) = name.split_once("to")?;
    let number = |text: &str| if text.len() == 5 { text.parse::<u32>().ok() } else { None };
    Some((number(from)?, number(to)?))
}

/// Prints how much of the client the table knows at each state.
fn summarise(table: &Table) {
    let sheets = table.sheets();
    for sheet in &sheets {
        let (mut sized, mut bytes, mut unsized_, mut gone) = (0u64, 0u64, 0u64, 0u64);
        for (_, expect) in sheet.files.values() {
            match expect {
                Expect::File { len: None, .. } => unsized_ += 1,
                Expect::File { len: Some(len), .. } => {
                    sized += 1;
                    bytes += len;
                }
                Expect::Gone => gone += 1,
            }
        }
        println!(
            "  at {}.{}: {} files known with their length ({:.2} GiB), {} by checksum alone, {} known to be gone",
            sheet.state.version,
            sheet.state.minor,
            sized,
            bytes as f64 / (1u64 << 30) as f64,
            unsized_,
            gone
        );
    }
    // Every file the table names is something at its newest state.
    println!("  files named in all: {}", sheets.last().map_or(0, |sheet| sheet.files.len()));
}
