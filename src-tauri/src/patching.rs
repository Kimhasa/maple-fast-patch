//! A patch run: starting and stopping it, and turning what the engine reports into what
//! the screen, the taskbar and the records show.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mfp_engine::apply::Leftover;
use mfp_engine::plan::Plan;
use mfp_engine::{Error, Event, Options, Outcome, Source, Stage, download, preflight, stage};
use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{AppHandle, Manager, State};

use crate::address::{NotTaken, Taken, file_at, take};
use crate::desk::{look_after_run, look_now, outside, run_said, take_look, tell_app, update};
use crate::failed::{self, Failed, Traces, cause, files_named, folder_left, keep};
use crate::flow::{Figures, Flow, Patch, Progress, Refusal, RefusalKind, RunEnd, pick};
use crate::known::learn;
use crate::log::{open_log, write_line};
use crate::measure::{Measure, STEPS, Storage, drive_size, report_text};
use crate::offer::{Published, adopt_checked, checks_its_folder, given_checks_its_folder, starts_from};
use crate::ready::{Way, forget_what_was_known, read_by_run, work_left};
use crate::records::{
    Left, Patched, forget_left_run, install_mark, left_run, patch_at, record_minor, record_patched, record_run_target,
    record_version, records, write_whole,
};
use crate::settings::{PatchAlert, choose_immediate};
use crate::state::{Patcher, Site, Status, Target};
use crate::window::notify;
use crate::wording::{asks_about_address, describe_error, describe_run_error, turned_down};

/// What a run is asked to be of.
pub(crate) enum Wanted {
    /// What the screen offers: the run that stopped or was left unfinished, and otherwise
    /// the patch a check found; see [`pick`].
    Offered,
    /// The patch at the address the user gave. `agreed` says that they were asked about an
    /// address the app cannot vouch for, and said yes to this one.
    At { address: String, agreed: bool },
}

/// The patch a run fetches and applies.
struct Fetch {
    url: String,
    /// What its file is kept as in the install folder while a run is at it.
    file_name: String,
    size: u64,
    /// What it is called in the log and in the measurement: the version a patch the app
    /// found leads to, and the name of the file at an address the user gave.
    label: String,
    /// The patch as a check describes it, when it is one of the client's own. Where it
    /// leads is then known, and is written down once it has been applied.
    known: Option<Target>,
    /// The user gave its address. Any other patch is one a check found.
    given: bool,
}

impl Fetch {
    /// The patch a check found.
    fn found(target: &Target) -> Fetch {
        Fetch {
            url: target.url.clone(),
            file_name: target.file_name.clone(),
            size: target.size,
            label: target.label.clone(),
            known: Some(target.clone()),
            given: false,
        }
    }

    /// The patch at `url`, an address the user gave, of which the server says that it is
    /// `size` bytes long.
    fn given(site: &Site, url: &str, size: u64) -> Fetch {
        match patch_at(site, url, size) {
            Some(target) => Fetch { label: file_at(url).to_owned(), given: true, ..Fetch::found(&target) },
            None => {
                let name = file_at(url).to_owned();
                Fetch { url: url.to_owned(), file_name: name.clone(), size, label: name, known: None, given: true }
            }
        }
    }

    /// What a run of this patch goes by when it is taken up again: the address the user
    /// gave, or the name the file of a patch the app found is kept under.
    fn id(&self) -> &str {
        if self.given { &self.url } else { &self.file_name }
    }
}

fn site_named<'a>(patcher: &'a Patcher, server: &str) -> Result<&'a Site, Refusal> {
    patcher.site_named(server).ok_or_else(Refusal::no_folder)
}

/// Starts a patch run of what the screen offers for the client the page calls `server`; see
/// [`pick`].
#[tauri::command(async)]
pub(crate) fn start_patch(app: AppHandle, patcher: State<Patcher>, server: String) -> Result<(), Refusal> {
    begin(&app, &patcher, site_named(&patcher, &server)?, Wanted::Offered)
}

/// Chooses the immediate way and starts the run of what the screen offers for the client the
/// page calls `server`: the user took that way where it was offered for a run that went the
/// usual way and was turned down for room. As choosing 즉시 패치 where the way of patching is
/// chosen and then pressing the button would: the choice is the app's, for every client, and
/// is kept whether or not a run is begun. A choice that cannot be written down begins nothing.
///
/// The run is begun before the looks and the other desks are told of the choice: a patch of
/// the other client that waited for the room the usual way asks for does not take the turn
/// from it. Only a round of that desk in the moment this run's own look is made still could.
#[tauri::command(async)]
pub(crate) fn start_immediate(app: AppHandle, patcher: State<Patcher>, server: String) -> Result<(), Refusal> {
    let site = site_named(&patcher, &server)?;
    let begun = match choose_immediate(&patcher) {
        Ok(()) => begin(&app, &patcher, site, Wanted::Offered),
        Err(said) => Err(Refusal::new(RefusalKind::Nothing, said)),
    };
    // What a run asks of the drive goes by the way that is chosen: every folder is looked at
    // again at once, as when the way is chosen on the page, and the page and the desks are
    // told what is set now.
    patcher.sites.iter().for_each(|site| site.flow.lock().unwrap().look_soon());
    tell_app(&app, &patcher);
    begun
}

/// Starts a run of the patch at `address`, which the user gave, for the client the page
/// calls `server`.
///
/// Whether a patch is fetched from that address is decided here and not on the page; see
/// [`take`]. An address on a server of Nexon's that is not among the client's own patch
/// files is not begun: the start is turned down as [`RefusalKind::Ask`], for the page to
/// ask, and the address waits for [`confirm_patch_address`].
#[tauri::command(async)]
pub(crate) fn start_patch_at(
    app: AppHandle,
    patcher: State<Patcher>,
    server: String,
    address: String,
) -> Result<(), Refusal> {
    let site = site_named(&patcher, &server)?;
    // Whatever address was asked about before is no longer the one in question.
    site.asked_about.lock().unwrap().take();
    begin(&app, &patcher, site, Wanted::At { address, agreed: false })
}

/// Starts the run of the patch at the address the user was asked about, for the client the
/// page calls `server`: they have said yes.
///
/// The yes is for the one address that was asked about, which the backend has kept, and
/// is used up by this. Nothing the page says here names an address or stays said.
#[tauri::command(async)]
pub(crate) fn confirm_patch_address(app: AppHandle, patcher: State<Patcher>, server: String) -> Result<(), Refusal> {
    let site = site_named(&patcher, &server)?;
    let asked_about = site.asked_about.lock().unwrap().take();
    let address = asked_about.ok_or_else(Refusal::no_patch)?;
    begin(&app, &patcher, site, Wanted::At { address, agreed: true })
}

/// What `address` is taken for as an address of a patch for the client of `site`, or the
/// sentence that says why it is not taken; see [`take`].
fn taken(site: &Site, address: &str) -> Result<Taken, Refusal> {
    take(address, &site.patch_files()).map_err(|why| {
        let sentence = match why {
            NotTaken::NotAnAddress => "패치 주소가 아닙니다.",
            NotTaken::NotNexons => "넥슨 패치 서버 주소가 아닙니다.",
        };
        Refusal::new(RefusalKind::Address, sentence)
    })
}

/// Whether a patch at `address` is fetched in a way nobody on the line can change. A build
/// made for trying the app out (`trying_out`) also fetches from a made-up server on this PC,
/// which speaks plain HTTP.
fn fetched_safely(address: &str, trying_out: bool) -> bool {
    trying_out || address.starts_with("https://")
}

/// Begins a run in the folder of `site`: for the user who asked for one, or for the app
/// itself (see [`crate::flow::decide`]). Says why not, when none is begun.
///
/// The folder is looked at first. What the desk last saw may be a few seconds old, and a
/// run must not begin by that.
pub(crate) fn begin(app: &AppHandle, patcher: &Patcher, site: &Site, wanted: Wanted) -> Result<(), Refusal> {
    if patcher.turn_taken() || site.diagnosis.lock().unwrap().checking() {
        return Err(Refusal::busy());
    }
    // An address is known from here on in the one spelling it is asked for in.
    let (address, agreed) = match &wanted {
        Wanted::At { address, agreed } => (Some(taken(site, address)?.url), *agreed),
        Wanted::Offered => (None, false),
    };
    // A folder that is still being put back after an apply that was cut off is at work:
    // nothing begins in it until it is back, and the footer says what is waited for.
    if look_now(app, patcher, site).putting_back {
        return Err(Refusal::busy());
    }
    // The patch and the folder it is for are taken from the same look, in one breath. A
    // folder that is changed in this very moment is not given the patch of the one before.
    // So is the version the folder is at, as the screen shows it.
    let (picked, folder, continued, from) = {
        let world = outside(patcher, site).world;
        let flow = site.flow.lock().unwrap();
        let facts = flow.facts(&world);
        let picked = pick(&facts, address.as_deref(), flow.left())?;
        let folder =
            flow.status.as_ref().and_then(|status| status.install_dir.clone()).ok_or_else(Refusal::no_folder)?;
        let continued = picked.address().is_some_and(|address| facts.continues(address));
        let from = flow.status.as_ref().and_then(|status| status.version.clone());
        (picked, folder, continued, from)
    };
    let (install_dir, place) = (PathBuf::from(&folder), patcher.place(site).ok_or_else(Refusal::no_folder)?);
    let fetch = match &picked.patch {
        Patch::Given(address) => {
            // The rule is held against every address a run is begun of, also one that is
            // gone on with: what a run left on record of itself is a file like any other.
            let taken = taken(site, address)?;
            // Nexon's, and not among this client's own patch files: the user is asked
            // first. A run that is gone on with was begun with that settled.
            if !(taken.own || agreed || continued) {
                *site.asked_about.lock().unwrap() = Some(taken.url);
                return Err(Refusal::new(RefusalKind::Ask, &asks_about_address(site.client.title)));
            }
            // The server is asked whether the file is there, and how large it is.
            let there = download::probe(&taken.url).map_err(|err| {
                let (message, details) = describe_error(site.client.title, &err);
                Refusal { kind: RefusalKind::Address, messages: std::iter::once(message).chain(details).collect() }
            })?;
            Fetch::given(site, &taken.url, there.len)
        }
        Patch::Server(target) => {
            let unchanged = || {
                let found = site.found_for(&install_dir).filter(|found| found.target.as_ref() == Some(target));
                found.is_some_and(|found| found.mark == install_mark(site, &install_dir))
            };
            // The patch was found for the folder as its files were at the last check, and
            // so was what proves which version the folder is at. Files that have changed
            // since are another folder to ask about: the server is asked first. A folder
            // that a run left partly new is not what any check found it as, and takes the
            // one patch that is on record for it.
            if !mfp_engine::run::half_patched(&install_dir) && !unchanged() {
                site.log("not starting: the folder is not as the last check found it. asking again");
                site.forget_found();
                update(app, patcher, site, |flow| flow.ask_again(Instant::now()));
                return Err(Refusal::busy());
            }
            if !fetched_safely(&target.url, cfg!(debug_assertions)) {
                return Err(Refusal::no_patch());
            }
            Fetch::found(target)
        }
    };
    // The one turn there is for a run is taken in the same breath as the run takes the
    // screen: a site's run is at work exactly while its phase says so.
    let begun = update(app, patcher, site, |flow| {
        // Not for a folder the site has left in the meantime.
        let here = flow.status.as_ref().is_some_and(|status| status.install_dir.as_deref() == Some(folder.as_str()));
        let mut free = here && patcher.begin_run(site);
        // An app that is about to leave and start itself again begins no run; see `rights`.
        // Looked at once the turn is taken, as that side looks for a run once it has said
        // so: one of the two sees the other, and no run is begun to be cut off.
        if free && patcher.restarting.load(Ordering::SeqCst) {
            patcher.end_run();
            free = false;
        }
        // Nor is a run begun in a folder whose game files are being checked at the user's
        // word; see `diagnosis`. Looked at once the turn is taken, as that side looks for a
        // run once it has said that it checks: one of the two gives way. A diagnosis that
        // is at work by itself is ended instead, and made anew when the run has ended.
        if free {
            let mut diagnosed = site.diagnosis.lock().unwrap();
            if diagnosed.checking() {
                patcher.end_run();
                free = false;
            } else {
                diagnosed.put_off();
            }
        }
        if free {
            patcher.stop.store(false, Ordering::SeqCst);
            // A check still at work gives up, so the run does not have to wait for it. So
            // does one of another client: nobody asks the server while a run is at work.
            // Said after the turn is taken, and in that order: a check that is only now
            // beginning looks for a run once it has cleared this, and finds it.
            patcher.sites.iter().for_each(|any| any.check_stop.store(true, Ordering::SeqCst));
            flow.begin(&picked, Instant::now());
        }
        free
    });
    if !begun {
        return Err(Refusal::busy());
    }
    tell_app(app, patcher);

    let app = app.clone();
    std::thread::spawn(move || run(&app, place, install_dir, fetch, from));
    Ok(())
}

/// A run, from its turn at the folder to its end. The site it is of is the one at `place`.
/// `from` is the version the folder was at as the run was begun, as the screen showed it.
fn run(app: &AppHandle, place: usize, install_dir: PathBuf, fetch: Fetch, from: Option<String>) {
    let patcher = app.state::<Patcher>();
    let site = &patcher.sites[place];
    let stop = patcher.stop.clone();
    // A check that is still at work finishes first: it may be using the same files.
    let busy = site.busy.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    update(app, &patcher, site, Flow::at_work);
    let awake = StayAwake::start();

    let wishes = *patcher.settings.lock().unwrap();
    // The patch file is kept in the install folder. The game's drive has to have room for
    // the new game files anyway; the system drive may have none to spare.
    let dest = stage::Dirs::new(&install_dir).download().join(&fetch.file_name);
    let source = Source::Url { url: fetch.url.clone(), dest: dest.clone() };
    let options = Options { install_dir, source, immediate: wishes.immediate, storage: wishes.storage.choice() };
    let mut reporter = Reporter::new(app.clone(), place);
    reporter.download_to = dest.clone();
    reporter.screen.patch = file_at(&fetch.url).to_owned();
    // A run of this same patch that was left unfinished is carried on: the bar starts
    // where it had come to and the time already spent counts, also after the app was
    // closed in between.
    let id = fetch.id().to_owned();
    // Whatever that run left, the patch file it downloaded included, is in the work
    // folder.
    let work = options.install_dir.join(preflight::WORK_DIR_NAME).is_dir();
    let recorded = left_run(site, &options.install_dir, &id);
    let left = recorded.clone().filter(|_| work);
    if let Some(left) = &left {
        reporter.screen.floor = left.percent;
        reporter.before = left.active;
    }
    // A folder that a run left partly new takes only the rest of that same patch; the
    // engine turns a run of any other down. Such an attempt must not write over what
    // is known of the run to finish, or that patch could not be offered again. So in
    // such a folder only the run that is on record keeps records, and only its figures
    // are kept for the measurement.
    let half_patched = mfp_engine::run::half_patched(&options.install_dir);
    let keeps_records = !half_patched || recorded.is_some();
    // The figures of this patch so far, when a run of it was paused or failed earlier
    // in this session. Otherwise the measuring begins here. What an earlier session did
    // of the patch is then not in the time each step took, and the measurement says so;
    // the files it changed and the times it was paused are counted on from its record.
    let measured = if keeps_records { site.measure.lock().unwrap().take() } else { None };
    reporter.measure = match measured.filter(|kept| kept.id == id && kept.install == options.install_dir) {
        Some(kept) => kept,
        None => {
            let mut measure = Measure {
                id: id.clone(),
                install: options.install_dir.clone(),
                label: fetch.label.clone(),
                size: fetch.size,
                space: drive_size(&options.install_dir).zip(preflight::free_space(&options.install_dir).ok()),
                ..Measure::default()
            };
            if let Some(left) = &left {
                measure.take_up(left);
            }
            measure
        }
    };
    reporter.screen.tried = half_patched;
    if !half_patched {
        record_run_target(site, &options.install_dir, fetch.known.as_ref().filter(|_| !fetch.given), &fetch.url);
    }
    if keeps_records {
        reporter.record = records(site, &options.install_dir).ok().map(|dir| (dir.join("run-left"), id));
    }
    reporter.log(&format!("start {} from {} in {}", fetch.label, fetch.url, options.install_dir.display()));
    if adopt_checked(site, &dest) {
        reporter.log("the patch file is the one the check had downloaded");
    }
    // A patch is only applied to a folder there is something to hold it against: the files
    // it names as what it starts from, or what is known of the folder's version. Whether
    // there is, is asked of the server where it is not known already; see
    // [`checks_its_folder`]. A folder that a run left partly new takes the rest of the patch
    // that run was begun with, and nothing is asked.
    let shelf = Published::of(site);
    let checks = match &fetch.known {
        _ if half_patched => Ok(true),
        Some(target) if !fetch.given => checks_its_folder(site, &options.install_dir, target, &shelf),
        known => {
            let from = known.as_ref().and_then(starts_from);
            given_checks_its_folder(site, &options.install_dir, &fetch.url, from, &shelf)
        }
    };
    let result = match checks {
        Ok(true) => mfp_engine::run_for(&site.programs(), &options, &stop, &mut |event| {
            // The run found an apply cut off, and put the folder back without being able to
            // vouch for it as the version before that patch. What the app had on record of
            // the folder is forgotten before this run adds to it.
            if matches!(event, Event::Restored(Leftover::PutBack)) {
                forget_what_was_known(site, &options.install_dir);
            }
            reporter.handle(event)
        }),
        // Nothing was fetched and nothing changed. The game's own launcher still brings
        // the game up to date, which is what a patch in a form this app does not take
        // comes to as well.
        Ok(false) => Err(Error::UnknownForm(
            "it names no file it starts from, and nothing proves which version the folder is at".to_owned(),
        )),
        Err(err) => Err(err),
    };
    reporter.time_step(None);
    // Where the run was, and what it had done to the folder, as far as a run that failed says.
    let (step, traces) = (reporter.screen.begun.then(|| reporter.step()), reporter.traces);
    let seconds = reporter.active().as_secs();
    // What the patch changed is counted over every run of it, as its time is.
    let result = result.map(|outcome| {
        let files_changed = reporter.measure.files_in_all(outcome.files_changed);
        Outcome { files_changed, ..outcome }
    });
    match &result {
        Ok(outcome) => {
            let way = if outcome.immediate { ", replaced as they were built" } else { "" };
            reporter.log(&format!("done, {} file(s) changed{way}", outcome.files_changed));
            // What the patch says of the game's files is added to what is known of them,
            // where it adds something: the patch file itself is gone with the work folder
            // by now, and what the engine read of it is what there is.
            let learning = reporter.plan.take().map(|plan| learn(site, fetch.known.as_ref(), &plan));
            if let Some(line) = learning.and_then(|learning| learning.line()) {
                reporter.log(&line);
            }
            forget_left_run(site, &options.install_dir);
            *site.report.lock().unwrap() = Some(report_text(app, &reporter.measure, seconds, outcome));
        }
        Err(err) => {
            reporter.log(&format!("ended: {err}"));
            // The run may be taken up again, in this session or another. What it adds to
            // the counts goes on record with where it came to.
            let placed = std::mem::take(&mut reporter.placed);
            reporter.measure.add_unfinished(placed, matches!(err, Error::Stopped));
            reporter.settle();
            if keeps_records {
                *site.measure.lock().unwrap() = Some(reporter.measure.clone());
            }
        }
    }
    // A run that was paused and left something to go on with keeps its figure on the
    // taskbar, marked as paused: what it built, or part of the patch file. That is what
    // the status calls a run that can be continued. Any other end takes the figure away.
    let partial = download::part_path(&dest).exists();
    let unfinished = partial || work_left(&options.install_dir);
    let rests = matches!(&result, Err(Error::Stopped)) && unfinished;
    taskbar_progress(app, rests.then(|| (ProgressBarStatus::Paused, reporter.percent())));

    // A run that failed, or was turned down once it had begun, is also said as text to copy.
    let (end, failure_text) = match result {
        Ok(outcome) => {
            // Where the patch left the install is remembered, when it is known where that
            // is: for a patch the app found, and for one of the client's own that the user
            // gave the address of.
            if let Some(target) = &fetch.known {
                record_version(site, &options.install_dir, target.version);
                if let Some(minor) = target.minor {
                    record_minor(site, &options.install_dir, target.version, minor);
                }
            }
            // That this app patched the folder last, and when, is said with its version from
            // now on: by the clock of this PC, at the moment the run finished.
            let finished = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
            record_patched(site, &options.install_dir, patched(&fetch, finished));
            // The install changed; work out afresh what it can take next.
            site.forget_found();
            (RunEnd::Done { seconds, files: outcome.files_changed }, None)
        }
        Err(Error::Stopped) => (RunEnd::Stopped, None),
        Err(err) => {
            let (message, details) = describe_run_error(site.client.title, &err, half_patched);
            let install = &options.install_dir;
            let way = Way { chosen: options.immediate, half_patched };
            let begun = Begun { fetch: &fetch, install, from, way };
            let left = (mfp_engine::run::half_patched(install), mfp_engine::run::cut_off(install));
            let failure = failure_of(site, begun, &err, &message, step, &traces, left);
            // Said by the clock of this PC, at the moment the run ended.
            let ended = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
            let text = failed::text(&app.package_info().version.to_string(), ended, &failure);
            let end = match turned_down(&err) {
                true => RunEnd::Refused { message, details, short_of_room: short_of_room_alone(&err, way) },
                false => RunEnd::Failed { message, details },
            };
            (end, Some(text))
        }
    };
    drop(awake);
    drop(busy);
    // What the run read of the patch it was given the address of is of no use to the looks,
    // which measure the patch a check found.
    let plan = reporter.plan.take().filter(|_| !fetch.given);
    let looked = look_at_end(site, &end, &dest, plan, |site| look_after_run(&patcher, site));

    // Someone who is not looking at the window is told how it ended. Not someone who closed
    // the window on the run: the app goes.
    let leaving = || patcher.closing.load(Ordering::SeqCst);
    let away = app
        .get_webview_window("main")
        .is_some_and(|window| window.is_minimized().unwrap_or(false) || !window.is_focused().unwrap_or(true));
    let alert = patcher.settings.lock().unwrap().patch_alert;
    if let Some(word) = ended_word(&end, alert).filter(|_| away && !leaving()) {
        notify(app, site, word);
    }
    // The run gives up its turn in the same breath as its end is taken in, so that nothing
    // is looked at, asked or begun in between by what was known before the run. The desk
    // left the folder alone meanwhile: it looks at it and asks the server at once, and
    // decides by how the run ended what the app does next.
    let leaves = update(app, &patcher, site, |flow| {
        patcher.end_run();
        // The window was closed during the run: now that it has stopped, the app can go,
        // and the screen stays as it is until then.
        let leaves = leaving();
        if !leaves {
            take_end(site, flow, looked, end, failure_text, Instant::now());
        }
        leaves
    });
    if leaves {
        app.exit(0);
        return;
    }
    tell_app(app, &patcher);
}

/// What a run set out as, for what is said of it should it fail: the patch, the install
/// folder, the version the folder was at as the run was begun (as the screen showed it), and
/// the way the run goes.
struct Begun<'a> {
    fetch: &'a Fetch,
    install: &'a Path,
    from: Option<String>,
    way: Way,
}

/// What is said of a run that set out as `begun` and failed as `err`, which the screen says
/// as `message`. The run was at `step` as the screen showed it, and had gone through
/// `traces`. `left` is what the engine says of the folder once the run has ended: that a run
/// left it partly new, and that an apply in it is still to be undone; see [`folder_left`].
fn failure_of(
    site: &Site,
    begun: Begun,
    err: &Error,
    message: &str,
    step: Option<Stage>,
    traces: &Traces,
    (half_patched, cut_off): (bool, bool),
) -> Failed {
    let Begun { fetch, install, from, way } = begun;
    Failed {
        server: site.client.server,
        step,
        cause: cause(message, install),
        from,
        to: fetch.known.as_ref().map(|target| target.label.clone()),
        // A folder that a run left partly new goes on the immediate way, whatever was
        // chosen; see `Options::immediate`.
        immediate: way.half_patched || way.chosen,
        folder: folder_left(traces, way.half_patched, half_patched, cut_off),
        files: files_named(err, install),
    }
}

/// The look at the folder of `site` that is made once a run that ended as `end` has ended, and
/// before the run gives up its turn, by `look`. Made for a run that went the usual way and was
/// turned down for room alone: the screen that says so then says at once whether the
/// immediate way has that room (see [`take_end`]), and does not change under the user a
/// moment later. Such a run hands on `plan`, what it read of its patch file `dest`, so that
/// the file is not read again for that. Any other end has no look made here: the desk makes
/// one once the run has given up its turn.
fn look_at_end(
    site: &Site,
    end: &RunEnd,
    dest: &Path,
    plan: Option<Arc<Plan>>,
    look: impl FnOnce(&Site) -> Status,
) -> Option<Status> {
    if !matches!(end, RunEnd::Refused { short_of_room: true, .. }) {
        return None;
    }
    if let Some(plan) = plan {
        read_by_run(site, dest, Arc::unwrap_or_clone(plan));
    }
    Some(look(site))
}

/// Takes in how the run of `site` on the screen of `flow` ended, at `now`. The text of a run
/// that failed (`failure_text`) is kept under the number [`Flow::end`] gave its failure: the
/// page asks for it by that number, and it is there before the page is told of the failure.
/// Any other end keeps none.
///
/// A look at the folder that was made once the run had ended (`looked`) is taken in after the
/// end, as the desk's first look after a run would be: of another folder, it takes the run
/// off the screen with the folder it was of. The screen that says how the run ended goes by
/// the folder as the run left it, and whether the immediate way is offered for the run is
/// decided by that look, once; see [`Flow::decide_offer`]. The page is told of it all at once.
fn take_end(
    site: &Site,
    flow: &mut Flow,
    looked: Option<Status>,
    end: RunEnd,
    failure_text: Option<String>,
    now: Instant,
) {
    flow.end(end, now);
    if let Some(status) = looked {
        take_look(site, flow, status, now);
    }
    flow.decide_offer();
    let shown = flow.run.as_ref().and_then(|run| run.failure.as_ref()).map(|failure| failure.id);
    keep(site, shown.zip(failure_text));
}

/// Whether a run that went `way` and ended with `err` went the usual way and was turned down
/// for room on the drive, and for nothing else. The immediate way may have that room; see
/// [`crate::shown`]. A folder that a run left partly new goes the immediate way already.
fn short_of_room_alone(err: &Error, way: Way) -> bool {
    let usual = !way.chosen && !way.half_patched;
    let room_alone = |problems: &[preflight::Problem]| {
        !problems.is_empty()
            && problems.iter().all(|problem| matches!(problem, preflight::Problem::NotEnoughSpace { .. }))
    };
    usual && matches!(err, Error::Blocked(problems) if room_alone(problems))
}

/// What the notification of a run that ended as `end` says, where `alert` shows one. A run
/// that failed, or was turned down once it had begun, is a failure. One that was paused is
/// told of by none.
fn ended_word(end: &RunEnd, alert: PatchAlert) -> Option<&str> {
    let (word, failure) = match end {
        RunEnd::Done { .. } => (Some("패치가 완료되었습니다."), false),
        RunEnd::Failed { .. } => (Some("패치에 실패했습니다."), true),
        // A run that was turned down says what was in the way, as its dialog does.
        RunEnd::Refused { message, .. } => (message.lines().next(), true),
        RunEnd::Stopped => (None, false),
    };
    word.filter(|_| alert.shows(failure))
}

/// What is written down of a run of `fetch` that finished applying it at `at`, in seconds
/// since 1970: where the patch led to, as far as that is known.
fn patched(fetch: &Fetch, at: u64) -> Patched {
    Patched { to: fetch.known.as_ref().map(|target| (target.version, target.minor)), at }
}

/// Keeps Windows from going to sleep for as long as it lives. The display may still turn
/// off.
struct StayAwake;

impl StayAwake {
    fn start() -> StayAwake {
        #[cfg(windows)]
        // SAFETY: the call takes flags only and affects this thread's power request.
        unsafe {
            use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        }
        StayAwake
    }
}

impl Drop for StayAwake {
    fn drop(&mut self) {
        #[cfg(windows)]
        // SAFETY: as above; this withdraws the request made in `start` on the same thread.
        unsafe {
            use windows_sys::Win32::System::Power::{ES_CONTINUOUS, SetThreadExecutionState};
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

/// Asks the run that is at work for the client the page calls `server` to stop at the next
/// safe point: a pause. What is done so far is kept.
#[tauri::command]
pub(crate) fn stop_patch(app: AppHandle, patcher: State<Patcher>, server: String) {
    if patcher.site_named(&server).is_some_and(|site| patcher.running_for(site)) {
        stop(&app, &patcher, false);
    }
}

/// Asks the run at work to stop at the next safe point. With `leaving` the window was
/// closed on it, and the app goes once the run has stopped. Says whether there was a run to
/// ask: one that has just ended is not one.
pub(crate) fn stop(app: &AppHandle, patcher: &Patcher, leaving: bool) -> bool {
    let Some(site) = patcher.running() else { return false };
    update(app, patcher, site, |flow| {
        let asked = flow.stop(leaving);
        if asked {
            // Said while the run's end cannot be taken in, so the run finds it when it ends.
            patcher.closing.fetch_or(leaving, Ordering::SeqCst);
            patcher.stop.store(true, Ordering::SeqCst);
        }
        asked
    })
}

/// How long a file name stays on the activity line before the next one takes its place.
/// Hundreds of small files go by in a second, and a name that changes that fast cannot be read.
const NAME_HOLD: Duration = Duration::from_millis(400);
/// How long what a run has written down of itself may go without being written again. The
/// figure on the bar is written whenever it changes. This is for the time the run has taken,
/// which grows while the bar stands still.
const SAVE_EVERY: Duration = Duration::from_secs(2);

/// Whether a run has to write down how far it has come before the screen is told that the
/// bar stands at `told`: the whole percent on record is another one, or the record is old.
///
/// What a restart shows is what is on record, and the app may be cut off at any moment. A
/// record written by the clock alone was up to two seconds behind the screen by then, and
/// the bar came back lower than it had been seen.
fn record_due(on_record: Option<u64>, told: f64, age: Duration) -> bool {
    on_record != Some(told as u64) || age >= SAVE_EVERY
}

/// How many more game files are in place for good once the engine has said `event`.
///
/// The engine names each such file once, as placed, and that is all a run counts while it
/// goes: not a file it begins on, not one it finds built, not one it removes. What the
/// run removed is in the figure the engine gives when the run is done, and only there.
fn placed_by(event: &Event) -> usize {
    usize::from(matches!(event, Event::Placed { .. }))
}

/// The step the screen is told, which is the engine's own but for one case: the download of
/// a patch file that is on this PC whole already (`whole`). The engine then only asks the
/// server whether the file is still the one it has, and fetches nothing. A download that
/// brings nothing is not shown as one. The screen goes straight on to the check of the file,
/// which is what follows.
fn shown_step(stage: Stage, whole: bool) -> Stage {
    if stage == Stage::Download && whole { Stage::VerifyPatch } else { stage }
}

/// Whether a step that has ended is one the run went through, and has a time of its own in
/// the measurement. A download that found the patch file on this PC whole (`whole`) is
/// not: nothing was fetched, and the moment it took to ask the server is no time of a
/// download. The screen does not show it as one either; see [`shown_step`].
///
/// A step no run of a patch went through has no line in the measurement. One that an
/// earlier run of the same patch went through keeps the time it took then.
fn went_through(stage: Stage, whole: bool) -> bool {
    shown_step(stage, whole) == stage
}

/// The stretch of the bar a step has, as where it begins and how long it is, 0 to 100: its
/// share of the whole run, as a rough guide.
///
/// A trial takes its share out of the build's: it was timed at 17 s where the build took
/// 93 s, which is 8 of the build's 50. A run without one (`tried` is not set) leaves the
/// build all 50, so nothing about its figure changes.
fn stretch(stage: Stage, tried: bool) -> (f64, f64) {
    match stage {
        Stage::Download => (0.0, 30.0),
        Stage::VerifyPatch => (30.0, 3.0),
        Stage::VerifyInstall => (33.0, 12.0),
        Stage::Trial => (45.0, 8.0),
        Stage::Rebuild if tried => (53.0, 42.0),
        Stage::Rebuild => (45.0, 50.0),
        Stage::Apply => (95.0, 5.0),
    }
}

/// Where the bar stands, 0 to 100, with `part` of a step's stretch done. It is never behind
/// `floor`, where an unfinished run of the patch had come to: the steps before that point
/// are gone through again, and the bar waits there for them.
fn bar((start, span): (f64, f64), part: f64, floor: f64) -> f64 {
    (start + span * part.clamp(0.0, 1.0)).max(floor)
}

/// What a step is called on the screen while it is at work.
fn status_of(stage: Stage) -> &'static str {
    match stage {
        Stage::Download => "패치 파일 다운로드 중",
        Stage::VerifyPatch => "패치 파일 검사 중",
        Stage::VerifyInstall => "게임 파일 검사 중",
        Stage::Trial => "패치 사전 확인 중",
        Stage::Rebuild => "새 게임 파일 생성 중",
        Stage::Apply => "게임 파일 반영 중",
    }
}

/// When the screen is told of what an event of the engine changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Due {
    /// At once: another step has begun, or a download turned out to be one after all.
    Now,
    /// With the next word the pace of the screen allows.
    InTurn,
    /// Not before the next event. A step that builds new files has named the next file, and
    /// what comes next says how far that file is: its first figure, or that it was put in
    /// place whole. Until then the line would name it without a figure.
    Later,
}

/// What a run's screen shows of it, as the engine's events have it: the step, its figures and
/// the bar, and the activity line with the figures of the file it names.
struct Screen {
    /// The run has said which step it is at. Until then it has no step.
    begun: bool,
    stage: Stage,
    done: u64,
    total: u64,
    /// Bytes of `done` this run did not work for: new files an earlier run had already built.
    kept: u64,
    /// What is being worked on right now, as the line above the bar words it.
    doing: Option<String>,
    /// How far the new file `doing` names has got, in a step that builds new files one at a
    /// time: as the engine counts its bytes, whole where it was found built or put in place.
    building: Option<Figures>,
    /// That line as the screen has it, and since when. It follows `doing` at a pace that can
    /// be read.
    shown: Option<String>,
    shown_at: Instant,
    /// The figures of the file on that line, once the engine has gone on from it while the
    /// line still holds it. The new files are built one at a time, so the file is finished
    /// by then.
    held: Option<Figures>,
    /// The patch file's name, as its address has it. The first two steps work on that file.
    patch: String,
    /// The download at work found the patch file there whole and has fetched nothing; see
    /// [`shown_step`].
    whole: bool,
    /// Where an unfinished run of this patch had come to. The bar does not go back behind
    /// it while the steps before are gone through again.
    floor: f64,
    /// Every new file is built once for nothing before the build proper: in this run, or in
    /// the run that left the folder partly new, which this one takes up without trying
    /// again. The build then has that much less of the bar, in both of them alike.
    tried: bool,
    /// What the patch file does, once the engine has read it: how long each new file is.
    plan: Option<Arc<Plan>>,
}

impl Screen {
    fn new(now: Instant) -> Screen {
        Screen {
            begun: false,
            stage: Stage::Download,
            done: 0,
            total: 0,
            kept: 0,
            doing: None,
            building: None,
            shown: None,
            shown_at: now,
            held: None,
            patch: String::new(),
            whole: false,
            floor: 0.0,
            tried: false,
            plan: None,
        }
    }

    /// Takes in what the engine says, and says when the screen is to be told of it.
    /// `patch_here` says whether the patch file is on this PC whole as the download begins.
    fn hear(&mut self, event: &Event, patch_here: bool) -> Due {
        match event {
            Event::Stage(stage) => {
                self.begun = true;
                self.tried |= *stage == Stage::Trial;
                (self.stage, self.done, self.total, self.kept) = (*stage, 0, 0, 0);
                self.whole = *stage == Stage::Download && patch_here;
                // The first two steps work on the patch file itself; the others name a game
                // file each as they go. The line and the figures of a file go together.
                let on_patch = matches!(stage, Stage::Download | Stage::VerifyPatch) && !self.patch.is_empty();
                self.doing = on_patch.then(|| self.line(&self.patch));
                (self.building, self.shown, self.held) = (None, None, None);
                Due::Now
            }
            Event::Progress { done, total } => {
                // The file that was here is not the one the server has now, and is fetched
                // after all. From here on the step shows for what it is.
                let fetched = self.stage == Stage::Download && self.whole && done < total;
                if fetched {
                    self.whole = false;
                    self.doing = (!self.patch.is_empty()).then(|| self.line(&self.patch));
                    self.shown = None;
                }
                (self.done, self.total) = (*done, *total);
                if fetched { Due::Now } else { Due::InTurn }
            }
            Event::File(name) => {
                let builds = self.builds();
                if builds {
                    self.go_on();
                }
                self.doing = Some(self.line(name));
                self.building = None;
                if builds { Due::Later } else { Due::InTurn }
            }
            Event::FileProgress { done, total } => {
                self.building = Some(Figures { done: *done, total: *total });
                Due::InTurn
            }
            // Found already built: it is being checked, not made, and is whole.
            Event::Kept { name, bytes } => {
                self.kept += bytes;
                self.go_on();
                self.doing = Some(format!("검사 중: {name}"));
                self.building = Some(Figures { done: *bytes, total: *bytes });
                Due::InTurn
            }
            // The immediate way puts a file it built in place as it goes, under its name: whole.
            Event::Placed { name } => {
                if self.builds() && self.building.is_none() && self.doing.as_ref() == Some(&self.line(name)) {
                    let length =
                        self.plan.as_ref().and_then(|plan| plan.entries.iter().find(|entry| entry.name == *name));
                    let total = length.map_or(0, |entry| entry.new_len());
                    self.building = Some(Figures { done: total, total });
                }
                Due::InTurn
            }
            Event::Plan(plan) => {
                self.plan = Some(Arc::clone(plan));
                Due::InTurn
            }
            Event::Space { .. } | Event::Restored(_) | Event::Storage { .. } => Due::InTurn,
        }
    }

    /// The step builds new files one at a time, and counts the bytes of each.
    fn builds(&self) -> bool {
        matches!(self.stage, Stage::Trial | Stage::Rebuild)
    }

    /// The engine goes on to another file. Where the line holds the one it was on, that file
    /// is finished, and is shown so for as long as the line holds it.
    fn go_on(&mut self) {
        if self.shown == self.doing {
            self.held = self.building.map(Figures::finished);
        }
    }

    /// Brings the line up to what is being worked on, `now` that the screen is told: at once
    /// where it shows nothing, and otherwise once it has shown what it has long enough to be
    /// read.
    fn show(&mut self, now: Instant) {
        let free = self.shown.is_none() || now.saturating_duration_since(self.shown_at) >= NAME_HOLD;
        if free && self.shown != self.doing {
            self.shown = self.doing.clone();
            self.shown_at = now;
        }
    }

    /// Shows what is being worked on, without waiting: for where a run that ends comes to.
    fn settle(&mut self) {
        self.shown = self.doing.clone();
    }

    /// The step as the screen is told it; see [`shown_step`].
    fn step(&self) -> Stage {
        shown_step(self.stage, self.whole)
    }

    /// The activity line for `name` in the current step, worded the way the game's own
    /// patcher words it: `생성 중: Map001.wz`.
    fn line(&self, name: &str) -> String {
        let doing = match self.step() {
            Stage::Download => "다운로드 중",
            Stage::VerifyPatch | Stage::VerifyInstall => "검사 중",
            Stage::Trial => "확인 중",
            Stage::Rebuild => "생성 중",
            Stage::Apply => "반영 중",
        };
        format!("{doing}: {name}")
    }

    /// Where the bar stands, 0 to 100.
    fn standing(&self) -> f64 {
        let step = self.step();
        // The figures of a download that is not shown as one are not those of the step that
        // is shown in its place, which has yet to begin.
        let part = if step != self.stage || self.total == 0 { 0.0 } else { self.done as f64 / self.total as f64 };
        bar(stretch(step, self.tried), part, self.floor)
    }

    /// Where the bar stands as the screen writes it: in whole percent.
    fn percent(&self) -> u64 {
        self.standing().floor() as u64
    }

    /// How far the file the line shows has got, where its own bytes are counted. The patch
    /// file is the step's whole work while it is downloaded and checked, once it is known
    /// how long it is. A new file is as the engine counts it, and a file that the line still
    /// holds after the engine has gone on from it is finished. The game's files are checked
    /// many at once, and new files are put in place whole: neither has figures of its own.
    fn file(&self) -> Option<Figures> {
        self.shown.as_ref()?;
        let step = self.step();
        match step {
            Stage::Download | Stage::VerifyPatch => {
                (step == self.stage && self.total > 0).then_some(Figures { done: self.done, total: self.total })
            }
            Stage::Trial | Stage::Rebuild if self.shown == self.doing => self.building,
            Stage::Trial | Stage::Rebuild => self.held,
            Stage::VerifyInstall | Stage::Apply => None,
        }
    }

    fn snapshot(&self) -> Progress {
        let step = self.step();
        Progress {
            percent: self.standing(),
            step: self.begun.then(|| step.into()),
            status: if self.begun { status_of(step) } else { "" },
            done: self.done,
            total: self.total,
            worked: self.done.saturating_sub(self.kept),
            // A step that has named no file yet shows none, not the last one of the step before.
            activity: self.shown.clone().unwrap_or_default(),
            file: self.file(),
        }
    }
}

/// Turns engine events into at most a dozen UI updates per second.
struct Reporter {
    app: AppHandle,
    /// The place of the run's site among the app's sites.
    place: usize,
    /// What the screen shows of the run.
    screen: Screen,
    last_emit: Instant,
    /// Where the patch file is downloaded to.
    download_to: PathBuf,
    /// How long this patch has been worked on: in earlier runs, and since this one began.
    before: Duration,
    started: Instant,
    /// Where the bar stood when the screen was last told. That figure is the one written
    /// down, so that what a restart shows is what was last seen.
    told: f64,
    /// Where this run writes down how far it has come, the patch it is a run of, when it
    /// last did so, and the whole percent it wrote then.
    record: Option<(PathBuf, String)>,
    saved_at: Instant,
    on_record: Option<u64>,
    /// Game files this run has put in place for good so far; see [`placed_by`].
    placed: usize,
    /// What the run has done to the install folder so far, for what a run that fails says
    /// it left of it; see [`folder_left`].
    traces: Traces,
    /// What the patch file does, once the engine has read it. A run that goes through
    /// adds it to what is known of the game's files; see [`learn`].
    plan: Option<Arc<Plan>>,
    /// Record of this run, kept for troubleshooting.
    log: Option<std::fs::File>,
    /// How the patch has gone, for the measurement that can be copied when it is done.
    measure: Measure,
    /// The step that is at work, and since when.
    timing: Option<(Stage, Instant)>,
    /// How far the download had come when it last said, to count what arrives.
    downloaded_to: Option<u64>,
    /// The percent the app's button in the taskbar shows, once this run has put one there.
    on_taskbar: Option<u64>,
}

/// Shows how far a run is on the app's button in the taskbar, or takes that away again.
/// It is all someone who has minimised the window sees of a run.
pub(crate) fn taskbar_progress(app: &AppHandle, shown: Option<(ProgressBarStatus, u64)>) {
    let (status, progress) = match shown {
        Some((status, percent)) => (status, Some(percent)),
        None => (ProgressBarStatus::None, None),
    };
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_progress_bar(ProgressBarState { status: Some(status), progress });
    }
}

impl Reporter {
    fn new(app: AppHandle, place: usize) -> Reporter {
        let log = open_log();
        let now = Instant::now();
        Reporter {
            app,
            place,
            screen: Screen::new(now),
            last_emit: now,
            download_to: PathBuf::new(),
            before: Duration::ZERO,
            started: now,
            told: 0.0,
            record: None,
            saved_at: now,
            on_record: None,
            placed: 0,
            traces: Traces::default(),
            plan: None,
            log,
            measure: Measure::default(),
            timing: None,
            downloaded_to: None,
            on_taskbar: None,
        }
    }

    /// Writes a line of this run to the log, as the run's site writes its lines.
    fn log(&mut self, text: &str) {
        let line = self.app.state::<Patcher>().sites[self.place].said(text);
        if let Some(log) = &mut self.log {
            write_line(log, &line);
        }
    }

    /// Adds the time the step at work has taken to its total, and begins timing `next`.
    /// A step the run did not go through adds nothing; see [`went_through`].
    fn time_step(&mut self, next: Option<Stage>) {
        let now = Instant::now();
        if let Some((stage, since)) = self.timing.take()
            && went_through(stage, self.screen.whole)
            && let Some(at) = STEPS.iter().position(|(step, _)| *step == stage)
        {
            self.measure.steps[at] += now - since;
        }
        self.timing = next.map(|stage| (stage, now));
    }

    fn handle(&mut self, event: Event) {
        self.placed += placed_by(&event);
        self.traces.heard(&event);
        match &event {
            Event::Stage(stage) => {
                self.log(&format!("step {stage:?}"));
                // Timed by what the screen had of the step before, which it is about to leave.
                self.time_step(Some(*stage));
                self.downloaded_to = None;
            }
            Event::Progress { done, .. } if self.screen.stage == Stage::Download => {
                // The first figure of the step is what was on disk before it. Only what
                // comes on top of that arrived now.
                if let Some(before) = self.downloaded_to {
                    self.measure.downloaded += done.saturating_sub(before);
                }
                self.downloaded_to = Some(*done);
            }
            Event::Placed { .. } => {
                // A file that went in ahead of the others stays there whatever becomes of
                // the run. It is on record at once, so that the count holds when the app is
                // cut off. Those of the apply are named together when it is finished: the
                // run is done the next moment, and its record goes with it.
                if self.screen.stage != Stage::Apply {
                    self.save();
                }
            }
            Event::Space { needed, available } => {
                self.log(&format!("space needed {needed} bytes, available {available} bytes"));
            }
            Event::Restored(_) => self.log("restored the install folder after an interrupted apply"),
            Event::Storage { file_system, seek_ms, seek_penalty, slow, readers, checkers, unbuffered } => {
                let seek = seek_ms.map_or("seek not measured".to_owned(), |ms| format!("seek {ms:.2} ms"));
                // What Windows says of the drive, which outweighs the time where it says
                // that the drive is an SSD.
                let penalty = match seek_penalty {
                    Some(true) => "seek penalty",
                    Some(false) => "no seek penalty",
                    None => "seek penalty not told",
                };
                let (kind, reads) =
                    (if *slow { "slow" } else { "fast" }, if *unbuffered { "unbuffered" } else { "buffered" });
                self.log(&format!(
                    "storage {file_system}, {seek}, {penalty}, {kind}: {readers} readers, {checkers} checkers, {reads}"
                ));
                let (file_system, seek_ms, readers, checkers) = (file_system.clone(), *seek_ms, *readers, *checkers);
                self.measure.storage = Some(Storage { file_system, seek_ms, readers, checkers });
            }
            Event::Plan(plan) => self.plan = Some(Arc::clone(plan)),
            _ => {}
        }
        let patch_here = matches!(event, Event::Stage(Stage::Download)) && self.download_to.is_file();
        let urgent = match self.screen.hear(&event, patch_here) {
            Due::Now => true,
            Due::InTurn => false,
            Due::Later => return,
        };
        if urgent || self.last_emit.elapsed() >= Duration::from_millis(80) {
            self.last_emit = Instant::now();
            self.screen.show(self.last_emit);
            self.tell(urgent);
            // The taskbar shows the figure the screen shows, and is only told when that
            // changes: a whole percent at a time.
            let percent = self.percent();
            if self.on_taskbar != Some(percent) {
                self.on_taskbar = Some(percent);
                taskbar_progress(&self.app, Some((ProgressBarStatus::Normal, percent)));
            }
        }
    }

    /// Tells the site where the run is, and through it the screen. A figure the record does
    /// not have yet is written down first, and at once when `urgent`; see [`record_due`].
    fn tell(&mut self, urgent: bool) {
        let progress = self.screen.snapshot();
        self.told = progress.percent;
        if urgent || record_due(self.on_record, self.told, self.saved_at.elapsed()) {
            self.save();
        }
        let patcher = self.app.state::<Patcher>();
        run_said(&self.app, &patcher, &patcher.sites[self.place], progress, urgent);
    }

    /// Where the bar stands as the screen writes it: in whole percent.
    fn percent(&self) -> u64 {
        self.screen.percent()
    }

    /// The step as the screen is told it; see [`shown_step`].
    fn step(&self) -> Stage {
        self.screen.step()
    }

    /// How long this patch has been worked on, pauses and restarts of the app not counted.
    fn active(&self) -> Duration {
        self.before + self.started.elapsed()
    }

    /// A run that ends unfinished says where it really came to. What the screen got last may
    /// be a moment old, and what is written down for the next run has to be the same figure.
    fn settle(&mut self) {
        self.screen.settle();
        self.tell(true);
    }

    /// Writes down how far the run has come, for the next run of the same patch: where the
    /// screen was last told the bar stands, and what every run of the patch so far comes to
    /// in time, in files changed for good and in pauses.
    fn save(&mut self) {
        self.saved_at = Instant::now();
        let Some((path, patch)) = &self.record else { return };
        let left = Left {
            patch: patch.clone(),
            percent: self.told,
            active: self.active(),
            files: self.measure.files + self.placed,
            pauses: self.measure.pauses,
        };
        // A write that did not get through leaves the record as it was, and is made again
        // with the next figure the screen is told.
        self.on_record = write_whole(path, &left.written()).is_ok().then_some(self.told as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{Phase, World};
    use crate::made::{Registered, game_at, no_install, patch_found_in, patch_to, room_for_immediate_only};
    use crate::offer::{CheckEnd, Checked};
    use crate::scratch::Scratch;
    use crate::shown::ButtonKind;
    use crate::state::{Availability, Step};
    use mfp_engine::plan::{Action, Entry};

    fn begins(name: &str) -> Event {
        Event::File(name.to_owned())
    }

    fn placed(name: &str) -> Event {
        Event::Placed { name: name.to_owned() }
    }

    /// How many files a run has in place for good after `events`, as it counts them.
    fn in_place(events: &[Event]) -> usize {
        events.iter().map(placed_by).sum()
    }

    /// The safe way, paused while it builds: what an earlier run built is found built, the
    /// rest is begun on, and no file is in place before the run's last step is finished.
    #[test]
    fn a_run_that_is_cut_off_before_its_apply_is_finished_has_put_nothing_in_place() {
        let paused = [
            Event::Stage(Stage::VerifyInstall),
            begins("Base.wz"),
            Event::Stage(Stage::Rebuild),
            Event::Kept { name: "Base.wz".to_owned(), bytes: 4096 },
            begins("Map.wz"),
            Event::Progress { done: 6000, total: 9000 },
            begins("Skill.wz"),
        ];
        assert_eq!(in_place(&paused), 0);
        // Nor does an apply that failed and was undone: the engine names none of its files.
        let rolled_back = Event::Restored(mfp_engine::apply::Leftover::RolledBack);
        let undone = [Event::Stage(Stage::Apply), begins("Base.wz"), begins("Map.wz"), rolled_back];
        assert_eq!(in_place(&undone), 0);
    }

    /// The way that replaces files as it builds them: each file counts from the moment the
    /// engine says it is in place, and for nothing the engine says before.
    #[test]
    fn a_file_counts_once_the_engine_names_it_as_placed() {
        let mut run = vec![Event::Stage(Stage::Rebuild), begins("Skill.wz"), begins("Sound.wz"), begins("Skill.wz")];
        assert_eq!(in_place(&run), 0);
        run.push(placed("Skill.wz"));
        assert_eq!(in_place(&run), 1);
        run.extend([begins("Sound.wz"), placed("Sound.wz"), begins("Map.wz")]);
        assert_eq!(in_place(&run), 2);
    }

    /// A patch that puts four files in place and removes one. In one run the engine reports
    /// five. Cut off with one file in place and a second built, and then finished, it has
    /// to come to five as well.
    #[test]
    fn the_runs_of_a_patch_come_to_what_one_run_of_it_reports() {
        let removed = 1;
        // Two files go in ahead of the others, two in the apply, which names them together
        // when it is finished.
        let in_one_run = [
            Event::Stage(Stage::Rebuild),
            begins("a.wz"),
            begins("a.wz"),
            placed("a.wz"),
            begins("b.wz"),
            begins("b.wz"),
            placed("b.wz"),
            begins("c.wz"),
            begins("d.wz"),
            Event::Stage(Stage::Apply),
            begins("c.wz"),
            begins("d.wz"),
            begins("old.wz"),
            placed("c.wz"),
            placed("d.wz"),
        ];
        let reported = in_place(&in_one_run) + removed;
        assert_eq!(reported, 5);
        assert_eq!(Measure::default().files_in_all(reported), 5);

        let cut_off = [Event::Stage(Stage::Rebuild), begins("a.wz"), begins("a.wz"), placed("a.wz"), begins("b.wz")];
        let mut measure = Measure::default();
        measure.add_unfinished(in_place(&cut_off), false);
        // The run that finishes the patch finds the second file built and puts it in place
        // at once. The engine's figure for that run is what it placed and what it removed.
        let last_run = [
            Event::Stage(Stage::Rebuild),
            Event::Kept { name: "b.wz".to_owned(), bytes: 4096 },
            begins("b.wz"),
            placed("b.wz"),
            begins("c.wz"),
            begins("d.wz"),
            Event::Stage(Stage::Apply),
            begins("c.wz"),
            begins("d.wz"),
            begins("old.wz"),
            placed("c.wz"),
            placed("d.wz"),
        ];
        assert_eq!(measure.files_in_all(in_place(&last_run) + removed), reported);
    }

    /// A run that is continued with its patch file already here asks the server about the
    /// file and fetches nothing. That moment is not written down as a download.
    #[test]
    fn a_download_that_fetched_nothing_is_no_step_the_run_went_through() {
        assert!(!went_through(Stage::Download, true));
        assert!(went_through(Stage::Download, false));
        for stage in [Stage::VerifyPatch, Stage::VerifyInstall, Stage::Trial, Stage::Rebuild, Stage::Apply] {
            assert!(went_through(stage, false), "{stage:?}");
        }
    }

    #[test]
    fn a_patch_file_that_is_here_whole_shows_no_download() {
        let shown = shown_step(Stage::Download, true);
        assert_eq!(shown, Stage::VerifyPatch);
        assert_eq!(status_of(shown), "패치 파일 검사 중");
        // The bar is where the check of the file begins.
        assert_eq!(bar(stretch(shown, false), 0.0, 0.0), 30.0);
    }

    #[test]
    fn a_patch_file_that_is_fetched_shows_the_download_and_no_other_step_is_shown_as_another() {
        assert_eq!(shown_step(Stage::Download, false), Stage::Download);
        assert_eq!(status_of(Stage::Download), "패치 파일 다운로드 중");
        for stage in [Stage::VerifyPatch, Stage::VerifyInstall, Stage::Trial, Stage::Rebuild, Stage::Apply] {
            assert_eq!(shown_step(stage, true), stage);
        }
    }

    #[test]
    fn the_steps_of_a_run_lie_end_to_end_along_the_bar() {
        use Stage::{Apply, Download, Rebuild, Trial, VerifyInstall, VerifyPatch};
        // Without a trial, and with one.
        let runs: [(&[Stage], bool); 2] = [
            (&[Download, VerifyPatch, VerifyInstall, Rebuild, Apply], false),
            (&[Download, VerifyPatch, VerifyInstall, Trial, Rebuild, Apply], true),
        ];
        for (steps, tried) in runs {
            let mut end = 0.0;
            for step in steps {
                let (start, span) = stretch(*step, tried);
                assert!((start - end).abs() < 1e-9, "{step:?} begins at {start}, the step before ends at {end}");
                end = start + span;
            }
            assert!((end - 100.0).abs() < 1e-9, "the last step ends at {end}");
        }
    }

    #[test]
    fn the_bar_waits_where_an_unfinished_run_had_come_to() {
        let floor = 69.25;
        let rebuild = stretch(Stage::Rebuild, false);
        // The steps before that point are gone through again without the bar going back.
        assert_eq!(bar(stretch(Stage::VerifyPatch, false), 0.0, floor), floor);
        assert_eq!(bar(stretch(Stage::VerifyInstall, false), 1.0, floor), floor);
        assert_eq!(bar(rebuild, 0.3, floor), floor);
        // Past it the figure is the run's own, as it is in a run that takes nothing up.
        assert_eq!(bar(rebuild, 0.5, floor), 70.0);
        assert_eq!(bar(rebuild, 0.5, 0.0), 70.0);
        // A step never goes past its own end.
        assert_eq!(bar(stretch(Stage::Download, false), 1.5, 0.0), 30.0);
    }

    #[test]
    fn a_new_whole_percent_goes_on_record_at_once() {
        let just_written = Duration::from_millis(80);
        assert!(record_due(None, 0.0, just_written));
        assert!(record_due(Some(68), 69.0, just_written));
        // Within the same percent the record waits for the clock: only the time on it grows.
        assert!(!record_due(Some(69), 69.99, just_written));
        assert!(record_due(Some(69), 69.99, SAVE_EVERY));
    }

    /// How a run ended is told as the user chose: every end but a pause, only the ends that
    /// are failures (a run turned down once it had begun is one), or none.
    #[test]
    fn a_run_that_ended_is_told_of_as_the_patch_alert_says() {
        let done = RunEnd::Done { seconds: 95, files: 718 };
        let mismatch = "새 게임 파일 검사에 실패했습니다.";
        let failed = RunEnd::Failed { message: mismatch.to_owned(), details: Vec::new() };
        let no_room = "디스크 공간이 부족합니다.\nC: 드라이브의 여유 공간을 34.6GB 이상 확보해 주세요(현재 15.8GB).";
        let refused = RunEnd::Refused { message: no_room.to_owned(), details: Vec::new(), short_of_room: true };
        let ends = [&done, &failed, &refused, &RunEnd::Stopped];
        let told = |alert: PatchAlert| ends.map(|end| ended_word(end, alert));
        let done_word = Some("패치가 완료되었습니다.");
        let failed_word = Some("패치에 실패했습니다.");
        let refused_word = Some("디스크 공간이 부족합니다.");
        assert_eq!(told(PatchAlert::All), [done_word, failed_word, refused_word, None]);
        assert_eq!(told(PatchAlert::Failures), [None, failed_word, refused_word, None]);
        assert_eq!(told(PatchAlert::Off), [None; 4]);
    }

    fn live() -> Site {
        Site::of(&mfp_kms::LIVE, PathBuf::from("data"), crate::harness::StandIns::default(), Registered::nowhere())
    }

    /// Whether an address is one a patch is fetched from is decided here, where the run is
    /// begun, and the page is told in a sentence why one is not.
    #[test]
    fn an_address_that_is_not_taken_is_turned_down_with_the_sentence_for_it() {
        let site = live();
        let refused = |address: &str| {
            let refusal = taken(&site, address).expect_err(address);
            assert_eq!(refusal.kind, RefusalKind::Address, "{address:?}");
            refusal.messages
        };
        assert_eq!(refused("https://example.com/Patch/00421/00420to00421.patch"), ["넥슨 패치 서버 주소가 아닙니다."]);
        let no_address = [
            "",
            "00420to00421.patch",
            "ftp://maplestory.dn.nexoncdn.co.kr/Patch/00421/00420to00421.patch",
            "https://maplestory.dn.nexoncdn.co.kr/Patch/00421/00420to00421.exe",
        ];
        for address in no_address {
            assert_eq!(refused(address), ["패치 주소가 아닙니다."], "{address:?}");
        }

        // One that is taken is known from then on in the one spelling it is asked for in.
        let own = taken(&site, " HTTPS://MAPLESTORY.DN.NEXONCDN.CO.KR:443/Patch/00421/00420to00421.patch ").unwrap();
        assert_eq!(own.url, "https://maplestory.dn.nexoncdn.co.kr/Patch/00421/00420to00421.patch");
        assert!(own.own);
        // One that is given with http, as the links that are handed round are, is that
        // same address, and is what a run by it is on record under.
        let handed_round = taken(&site, "http://maplestory.dn.nexoncdn.co.kr/Patch/00421/00420to00421.patch").unwrap();
        assert_eq!(handed_round, own);
        assert!(fetched_safely(&handed_round.url, false));
        // The other client's patches are Nexon's, and not this client's own.
        assert!(!taken(&site, &mfp_kms::TEST.patch_url(1207, 1208)).unwrap().own);

        // A build for trying the app out takes the made-up server it is pointed at. A build
        // that is given out is pointed at none, and takes no such address.
        let made_up = "http://127.0.0.1:18421/Patch/00901/00900to00901.patch";
        let trying_out = Site::of(
            &mfp_kms::LIVE,
            PathBuf::from("data"),
            crate::harness::StandIns::of_a_session(),
            Registered::nowhere(),
        );
        assert!(taken(&trying_out, made_up).unwrap().own);
        assert_eq!(refused(made_up), ["넥슨 패치 서버 주소가 아닙니다."]);
    }

    /// A patch the user gave the address of is called by the name of the file there. Where
    /// it is one of the client's own, it is otherwise the same patch a check would have
    /// found: kept under the same name, and written down as the version it leads to once
    /// it is applied. Of any other, where it leads is not known.
    #[test]
    fn a_patch_given_by_its_address_is_known_as_a_check_knows_it_when_it_is_one_of_the_clients_own() {
        let site = live();
        let files = "https://maplestory.dn.nexoncdn.co.kr";
        let main = Fetch::given(&site, &format!("{files}/Patch/00421/00420to00421.patch"), 1000);
        assert_eq!(
            (main.label.as_str(), main.file_name.as_str(), main.size),
            ("00420to00421.patch", "00420to00421.patch", 1000)
        );
        assert_eq!(main.known.as_ref().map(|target| (target.version, target.minor)), Some((421, None)));
        let minor = Fetch::given(&site, &format!("{files}/Patch/00421/Minor/03to04.patch"), 200);
        assert_eq!((minor.label.as_str(), minor.file_name.as_str()), ("03to04.patch", "00421-minor-03to04.patch"));
        assert_eq!(minor.known.as_ref().map(|target| (target.version, target.minor)), Some((421, Some(4))));

        for elsewhere in ["/PatchT/01208/01207to01208.patch", "/Patch/00421/00420to00421-fix.patch", "/Patch/a.patch"] {
            let other = Fetch::given(&site, &format!("{files}{elsewhere}"), 300);
            let name = elsewhere.rsplit('/').next().unwrap();
            assert_eq!((other.label.as_str(), other.file_name.as_str(), other.size), (name, name, 300), "{elsewhere}");
            assert!(other.known.is_none() && other.given, "{elsewhere}");
        }

        // A run by address goes by the address when it is taken up again, and a run of a
        // patch the app found by the name its file is kept under, as it always did.
        assert!(main.given && main.id() == main.url);
        let found = Fetch::found(main.known.as_ref().unwrap());
        assert!(!found.given && found.id() == "00420to00421.patch");
    }

    /// A run that went through is written down with where its patch led: a patch the app
    /// found, or one of the client's own at an address the user gave, to its version and
    /// minor. Of any other patch only the time is known.
    #[test]
    fn a_run_that_went_through_is_written_down_with_where_its_patch_led_as_far_as_that_is_known() {
        let site = live();
        let files = "https://maplestory.dn.nexoncdn.co.kr";
        let at = 1_795_000_000;
        let found = patch_at(&site, &format!("{files}/Patch/00422/00421to00422.patch"), 1000).unwrap();
        assert_eq!(patched(&Fetch::found(&found), at), Patched { to: Some((422, None)), at });
        let minor = Fetch::given(&site, &format!("{files}/Patch/00421/Minor/03to04.patch"), 200);
        assert_eq!(patched(&minor, at), Patched { to: Some((421, Some(4))), at });
        let other = Fetch::given(&site, &format!("{files}/Patch/00421/00420to00421-fix.patch"), 300);
        assert_eq!(patched(&other, at), Patched { to: None, at });
    }

    /// The world as it is on a quiet day: nothing set, nothing at work, the game open.
    fn world(now: Instant) -> World {
        World {
            auto_patch: false,
            auto_start: false,
            outdated: false,
            run_at_work: false,
            open: Some(true),
            sees_open: true,
            checking_files: false,
            update_asked: true,
            now,
        }
    }

    /// The live game's site with its folder looked at and the patch to 1.2.422 on the server.
    fn site_with_a_patch(now: Instant) -> Site {
        let site = live();
        {
            let mut flow = site.flow.lock().unwrap();
            flow.take_look(game_at(r"C:\Games\Maple"), now);
            let (epoch, checked) =
                (flow.folder_epoch, Checked { answer: patch_to("1.2.422"), end: CheckEnd::Answered });
            assert!(flow.take_answer(epoch, checked, Some(true), now, 1_795_000_000_000, &|_| 0));
        }
        site
    }

    /// Begins the run of the patch the screen offers, and has it at work.
    fn begin_run(flow: &mut Flow, now: Instant) {
        let picked = pick(&flow.facts(&world(now)), None, flow.left()).expect("a patch to begin");
        flow.begin(&picked, now);
        flow.at_work();
    }

    /// The run has come to checking the game's files, and says so.
    fn checking(flow: &mut Flow, now: Instant) {
        let progress = Progress {
            percent: 40.0,
            step: Some(Step::VerifyInstall),
            status: "게임 파일 검사 중",
            done: 1,
            total: 8,
            worked: 1,
            activity: "검사 중: Map001.wz".to_owned(),
            file: None,
        };
        flow.hear(progress, now);
    }

    /// The number of the failure the screen of `flow` shows.
    fn shown_as(flow: &Flow) -> Option<u64> {
        flow.run.as_ref().and_then(|run| run.failure.as_ref()).map(|failure| failure.id)
    }

    /// The text of a run that failed, or was turned down once it had begun, is there under the
    /// number the screen shows its failure with, once the screen shows it: on the screen of the
    /// run, and on the ready screen a run that came to no step goes back to. Under no other
    /// number.
    #[test]
    fn the_text_of_a_run_that_failed_is_kept_under_the_number_its_failure_is_shown_with() {
        let now = Instant::now();
        let mismatch = || RunEnd::Failed {
            message: "새 게임 파일 검사에 실패했습니다.".to_owned(),
            details: Vec::new(),
        };
        let no_room = RunEnd::Refused {
            message: "디스크 공간이 부족합니다.".to_owned(),
            details: Vec::new(),
            short_of_room: true,
        };
        for (end, at_a_step, phase) in
            [(mismatch(), true, Phase::Failed), (no_room, true, Phase::Failed), (mismatch(), false, Phase::Ready)]
        {
            let site = site_with_a_patch(now);
            let mut flow = site.flow.lock().unwrap();
            begin_run(&mut flow, now);
            if at_a_step {
                checking(&mut flow, now);
            }
            take_end(&site, &mut flow, None, end, Some("the text".to_owned()), now);
            assert_eq!(flow.phase, phase);
            let id = shown_as(&flow).expect("a failure on the screen");
            assert_eq!(failed::kept(&site, id).as_deref(), Some("the text"), "{phase:?}");
            assert_eq!(failed::kept(&site, id + 1), None, "{phase:?}");
        }
    }

    /// Only a run that went the usual way and was turned down for room on the drive, and for
    /// nothing else, is one the immediate way may be offered for.
    #[test]
    fn a_run_is_short_of_room_alone_only_when_it_went_the_usual_way_and_room_was_all_in_its_way() {
        use mfp_engine::preflight::Problem;
        let room = || Problem::NotEnoughSpace { volume: "C:".to_owned(), needed: 37_046_832_669, available: 17 << 30 };
        let blocked = |problems: Vec<Problem>| Error::Blocked(problems);
        let usual = Way { chosen: false, half_patched: false };
        assert!(short_of_room_alone(&blocked(vec![room()]), usual));
        // The immediate way that was chosen, and a folder that a run left partly new, which
        // goes that way whatever was chosen.
        for way in [Way { chosen: true, half_patched: false }, Way { chosen: false, half_patched: true }] {
            assert!(!short_of_room_alone(&blocked(vec![room()]), way), "{way:?}");
        }
        // Something else in the way, with the room or in its place.
        let others = [
            Problem::GameRunning { names: vec!["MapleStory.exe".to_owned()] },
            Problem::SpaceUnknown { volume: "C:".to_owned(), reason: "unreadable".to_owned() },
            Problem::LeftoverWork { dir: PathBuf::from("work") },
            Problem::ImmediateNeedsNtfs { file_system: "exFAT".to_owned() },
        ];
        for other in others {
            assert!(!short_of_room_alone(&blocked(vec![room(), other.clone()]), usual), "{other:?}");
            assert!(!short_of_room_alone(&blocked(vec![other.clone()]), usual), "{other:?}");
        }
        assert!(!short_of_room_alone(&blocked(Vec::new()), usual));
        // Turned down as no check turns a run down, or not turned down at all.
        let pinned = Error::PinnedToOtherPatch { pinned: "a".to_owned(), offered: "b".to_owned() };
        for err in [pinned, Error::NewFileMismatch("Map001.wz".to_owned()), Error::Stopped] {
            assert!(!short_of_room_alone(&err, usual), "{err}");
        }
    }

    /// A run that went the usual way and was turned down for room alone ends on the screen of
    /// the look that was made once it had ended. Where that look finds that the immediate way
    /// has the room, the screen offers that way from the moment it says how the run ended.
    /// Where it does not, or where no look was made, the run is tried again as any other.
    #[test]
    fn a_run_turned_down_for_room_alone_ends_offering_the_immediate_way_where_the_look_after_it_finds_the_room() {
        let now = Instant::now();
        let room_for_it = || room_for_immediate_only(game_at(r"C:\Games\Maple"));
        let looks = [
            (Some(room_for_it()), Some("즉시 패치 필요 공간: 4.2GB")),
            // The immediate way is short of room as well, or the drive does not take it.
            (Some(Status { immediate_fits: None, ..room_for_it() }), None),
            (None, None),
        ];
        for (looked, offered) in looks {
            let site = site_with_a_patch(now);
            let mut flow = site.flow.lock().unwrap();
            begin_run(&mut flow, now);
            checking(&mut flow, now);
            take_end(&site, &mut flow, looked, room_alone(), Some("the text".to_owned()), now);
            assert_eq!(flow.phase, Phase::Failed);
            let shown = crate::shown::shown(&flow.facts(&world(now)));
            assert_eq!(shown.immediate_offer.as_deref(), offered);
            let kind = if offered.is_some() { ButtonKind::Immediate } else { ButtonKind::Retry };
            assert_eq!(shown.button.kind, kind);
        }
    }

    /// A run that went the usual way and was turned down for room alone.
    fn room_alone() -> RunEnd {
        RunEnd::Refused {
            message: "디스크 공간이 부족합니다.\nC: 드라이브의 여유 공간을 34.6GB 이상 확보해 주세요(현재 15.8GB)."
                .to_owned(),
            details: Vec::new(),
            short_of_room: true,
        }
    }

    /// A run turned down for room alone, where the look made once it had ended finds another
    /// folder, or none: the run goes off the screen with the folder it was of, as it does at
    /// the desk's first look after any run, and nothing of its failure is kept to be copied.
    #[test]
    fn a_run_turned_down_for_room_alone_goes_with_its_folder_where_the_look_after_it_finds_another() {
        let now = Instant::now();
        for looked in [game_at(r"D:\Games\Maple"), no_install()] {
            let site = site_with_a_patch(now);
            let mut flow = site.flow.lock().unwrap();
            begin_run(&mut flow, now);
            checking(&mut flow, now);
            take_end(&site, &mut flow, Some(looked), room_alone(), Some("the text".to_owned()), now);
            assert_eq!((flow.phase, flow.run.is_none()), (Phase::Ready, true));
            assert_eq!(failed::kept(&site, 1), None);
            let shown = crate::shown::shown(&flow.facts(&world(now)));
            assert_eq!(shown.immediate_offer, None);
        }
    }

    /// The look at the folder once a run has ended is made for a run that went the usual way
    /// and was turned down for room alone, and for no other end. That run hands on what it read
    /// of its patch file: the look knows what a run of it needs, and has nothing left to read.
    #[test]
    fn only_a_run_turned_down_for_room_alone_is_looked_after_and_hands_on_what_it_read() {
        let scratch = Scratch::new("look-at-end");
        let (site, _, target, dest) = patch_found_in(&scratch);
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(&dest, vec![0u8; 1000]).unwrap();
        let plan = || {
            let plan = Plan {
                layout: mfp_engine::plan::Layout::Table,
                originals: Default::default(),
                entries: Vec::new(),
                contents_len: 0,
                reach: Default::default(),
            };
            Some(Arc::new(plan))
        };
        // What a run of it needs, as the look is told it, on an NTFS drive with 20 GB free.
        let room = |_: &Site, _: &Path, _: &Path| Some(mfp_engine::run::Room { safe: u64::MAX, immediate: 1 });
        let drive = |_: &Path| {
            let ntfs = mfp_engine::storage::Volume {
                file_system: "NTFS".to_owned(),
                seek_ms: None,
                seek_penalty: None,
                slow: false,
            };
            (Some(20 << 30), ntfs)
        };
        let look = |site: &Site| crate::ready::look_by(site, false, false, &room, &drive);
        let read = |site: &Site| site.read.lock().unwrap().read.as_ref().map(|(file, len, _)| (file.clone(), *len));

        let refused = |short_of_room| RunEnd::Refused { message: "a".to_owned(), details: Vec::new(), short_of_room };
        let went_wrong = RunEnd::Failed { message: "a".to_owned(), details: Vec::new() };
        for end in [refused(false), went_wrong, RunEnd::Stopped, RunEnd::Done { seconds: 95, files: 718 }] {
            assert!(look_at_end(&site, &end, &dest, plan(), |_| panic!("looked at")).is_none(), "{end:?}");
            assert_eq!(read(&site), None, "{end:?}");
        }

        let looked = look_at_end(&site, &refused(true), &dest, plan(), look).expect("a look");
        assert_eq!((looked.unread_patch.as_deref(), looked.immediate_fits), (None, Some((1, 20 << 30))));
        assert_eq!(read(&site), Some((dest.clone(), 1000)));

        // Taken in with the end of that run, it has the screen offer the immediate way from the
        // moment the screen says how the run ended. The run began on a look that did not know
        // yet what it needs.
        let now = Instant::now();
        let mut flow = site.flow.lock().unwrap();
        flow.take_look(crate::ready::look_by(&site, false, false, &|_, _, _| None, &drive), now);
        let answer = Availability { target: Some(target), latest: Some("Ver 1.2.422".to_owned()), error: None };
        let checked = Checked { answer, end: CheckEnd::Answered };
        let epoch = flow.folder_epoch;
        assert!(flow.take_answer(epoch, checked, Some(true), now, 1_795_000_000_000, &|_| 0));
        begin_run(&mut flow, now);
        checking(&mut flow, now);
        take_end(&site, &mut flow, Some(looked), refused(true), Some("the text".to_owned()), now);
        let shown = crate::shown::shown(&flow.facts(&world(now)));
        assert_eq!(shown.immediate_offer.as_deref(), Some("즉시 패치 필요 공간: 0.1GB"));
        assert_eq!(shown.button.kind, ButtonKind::Immediate);
    }

    /// A run that went through, or was paused, leaves no text of a failure: not even that of
    /// the run before it, which failed.
    #[test]
    fn a_run_that_went_through_or_was_paused_leaves_no_text_of_a_failure() {
        let now = Instant::now();
        for end in [RunEnd::Done { seconds: 95, files: 718 }, RunEnd::Stopped] {
            let site = site_with_a_patch(now);
            keep(&site, Some((1, "the run before".to_owned())));
            let mut flow = site.flow.lock().unwrap();
            begin_run(&mut flow, now);
            checking(&mut flow, now);
            take_end(&site, &mut flow, None, end.clone(), None, now);
            assert_eq!(shown_as(&flow), None, "{end:?}");
            assert_eq!(failed::kept(&site, 1), None, "{end:?}");
        }
    }

    /// What is said of a run that failed: whose it was, where it was, the version the folder
    /// was at as it was begun and the one its patch leads to, the way it went, and what it left
    /// of the folder. A folder that a run left partly new goes on the immediate way, whatever
    /// was chosen.
    #[test]
    fn a_run_that_failed_is_said_with_the_versions_it_went_between_and_the_way_it_went() {
        let site = live();
        let address = "https://maplestory.dn.nexoncdn.co.kr/Patch/00422/00421to00422.patch";
        let fetch = Fetch::found(&patch_at(&site, address, 1000).unwrap());
        let err = Error::NewFileMismatch("Map001.wz".to_owned());
        let install = Path::new(r"C:\Nexon\Maple");
        // The way the user chose, whether the folder was partly new as the run began, and
        // whether it is once the run has ended.
        let failure = |chosen, half_patched, marked| {
            let (message, _) = describe_run_error(site.client.title, &err, half_patched);
            let from = Some("Ver 1.2.421".to_owned());
            let begun = Begun { fetch: &fetch, install, from, way: Way { chosen, half_patched } };
            failure_of(&site, begun, &err, &message, Some(Stage::Rebuild), &Traces::default(), (marked, false))
        };
        // 02:24 on the 27th of November 2026, in Korea.
        let said = |failure: &Failed| failed::text("0.1.0", 1_795_713_840, failure);
        let expected = |way: &str, folder: &str| {
            format!(
                "\
Maple Fast Patch 0.1.0 · 2026.11.27 02:24

[패치 오류]
서버              본섭
단계              새 게임 파일 생성
원인              새 게임 파일 검사에 실패했습니다.
현재 버전         Ver 1.2.421
대상 버전         Ver 1.2.422
패치 방식         {way}
폴더 상태         {folder}

[관련 파일]
Map001.wz"
            )
        };

        // The usual way, which changes nothing before its apply.
        let usual = failure(false, false, false);
        assert_eq!((usual.from.as_deref(), usual.to.as_deref()), (Some("Ver 1.2.421"), Some("Ver 1.2.422")));
        assert_eq!((usual.immediate, usual.folder), (false, failed::Folder::Unchanged));
        assert_eq!(said(&usual), expected("일반 패치", "변경 없음"));
        // The run takes up the patch that a run before it left the folder partly new with,
        // the usual way being chosen.
        let resumed = failure(false, true, true);
        assert_eq!((resumed.from.as_deref(), resumed.to.as_deref()), (Some("Ver 1.2.421"), Some("Ver 1.2.422")));
        assert_eq!((resumed.immediate, resumed.folder), (true, failed::Folder::PartlyNew));
        assert_eq!(said(&resumed), expected("즉시 패치", "일부 반영"));
        // The immediate way in a folder that was whole: it marked the folder, and placed
        // nothing before it failed.
        let marked = failure(true, false, true);
        assert_eq!((marked.immediate, marked.folder), (true, failed::Folder::Unchanged));
        assert_eq!(said(&marked), expected("즉시 패치", "변경 없음"));
    }

    #[test]
    fn a_patch_is_fetched_over_https_and_nothing_else_except_by_a_build_for_trying_the_app_out() {
        let given_out = false;
        assert!(fetched_safely("https://maplestory.dn.nexoncdn.co.kr/Patch/00422/00421to00422.patch", given_out));
        let others = [
            "http://maplestory.dn.nexoncdn.co.kr/Patch/00422/00421to00422.patch",
            "HTTP://maplestory.dn.nexoncdn.co.kr/Patch/00422/00421to00422.patch",
            "ftp://maplestory.dn.nexoncdn.co.kr/Patch/00422/00421to00422.patch",
            "file:///C:/patches/00421to00422.patch",
            r"\\nas\patches\00421to00422.patch",
            " https://maplestory.dn.nexoncdn.co.kr/Patch/00422/00421to00422.patch",
            "",
        ];
        for address in others {
            assert!(!fetched_safely(address, given_out), "{address:?}");
        }
        // A made-up server on this PC speaks plain HTTP, and only a build for trying the
        // app out is ever pointed at one.
        assert!(fetched_safely("http://127.0.0.1:18421/Patch/00901/00900to00901.patch", true));
        // Where the clients' patches are published is fetched from in any build.
        for server in mfp_kms::Server::ALL {
            let client = server.client();
            assert!(fetched_safely(&client.patch_url(1207, 1208), given_out));
            assert!(fetched_safely(&client.minor_patch_url(1208, 1, 2), given_out));
        }
    }

    /// The screen of a run of the patch to 1.2.422, which has said nothing yet.
    fn a_run(now: Instant) -> Screen {
        let mut screen = Screen::new(now);
        screen.patch = "00421to00422.patch".to_owned();
        screen
    }

    /// Tells `screen` of `events` at `now` as the reporter does: the line is brought up to
    /// date after each event, but after one that waits for the next. Hands back what the
    /// screen is told then.
    fn told(screen: &mut Screen, events: impl IntoIterator<Item = Event>, now: Instant) -> Progress {
        for event in events {
            if screen.hear(&event, false) != Due::Later {
                screen.show(now);
            }
        }
        screen.snapshot()
    }

    /// The activity line, and the figures of the file it names.
    fn line(progress: &Progress) -> (&str, Option<Figures>) {
        (progress.activity.as_str(), progress.file)
    }

    fn of(done: u64, total: u64) -> Option<Figures> {
        Some(Figures { done, total })
    }

    fn named(name: &str) -> Event {
        Event::File(name.to_owned())
    }

    fn at(done: u64, total: u64) -> Event {
        Event::FileProgress { done, total }
    }

    fn step(done: u64, total: u64) -> Event {
        Event::Progress { done, total }
    }

    /// The patch file is the file of the download and of its check, and how far it has got is
    /// how far the step has: from the moment its length is known.
    #[test]
    fn the_patch_file_has_the_figures_of_its_download_and_of_its_check() {
        let now = Instant::now();
        let mut screen = a_run(now);
        assert_eq!(line(&screen.snapshot()), ("", None));
        let downloading = "다운로드 중: 00421to00422.patch";
        let shown = told(&mut screen, [Event::Stage(Stage::Download), step(0, 0)], now);
        assert_eq!(line(&shown), (downloading, None));
        let shown = told(&mut screen, [step(515_396_075, 1_288_490_189)], now);
        assert_eq!(line(&shown), (downloading, of(515_396_075, 1_288_490_189)));
        assert_eq!((shown.done, shown.total), (515_396_075, 1_288_490_189));
        let shown = told(&mut screen, [step(1_288_490_189, 1_288_490_189)], now);
        assert_eq!(line(&shown), (downloading, of(1_288_490_189, 1_288_490_189)));

        let checking = "검사 중: 00421to00422.patch";
        let shown = told(&mut screen, [Event::Stage(Stage::VerifyPatch)], now);
        assert_eq!(line(&shown), (checking, None));
        let shown = told(&mut screen, [step(0, 1_288_490_189), step(644_245_094, 1_288_490_189)], now);
        assert_eq!(line(&shown), (checking, of(644_245_094, 1_288_490_189)));
    }

    /// A download that finds the patch file here whole is shown as the check of the file, which
    /// has not begun: the figures of the download are not its own. A file that turns out not
    /// to be the server's any more is fetched after all, and shown as the download it is.
    #[test]
    fn a_patch_file_that_is_here_whole_has_no_figures_before_its_check_begins() {
        let now = Instant::now();
        let mut screen = a_run(now);
        assert_eq!(screen.hear(&Event::Stage(Stage::Download), true), Due::Now);
        screen.show(now);
        let shown = told(&mut screen, [step(1_288_490_189, 1_288_490_189)], now);
        assert_eq!(shown.step, Some(Step::VerifyPatch));
        assert_eq!(line(&shown), ("검사 중: 00421to00422.patch", None));
        let shown = told(&mut screen, [Event::Stage(Stage::VerifyPatch), step(0, 1_288_490_189)], now);
        assert_eq!(line(&shown), ("검사 중: 00421to00422.patch", of(0, 1_288_490_189)));

        let mut screen = a_run(now);
        screen.hear(&Event::Stage(Stage::Download), true);
        screen.show(now);
        assert_eq!(screen.hear(&step(0, 1_288_490_189), false), Due::Now);
        screen.show(now);
        let shown = told(&mut screen, [step(4_096, 1_288_490_189)], now);
        assert_eq!(shown.step, Some(Step::Download));
        assert_eq!(line(&shown), ("다운로드 중: 00421to00422.patch", of(4_096, 1_288_490_189)));
    }

    /// In the steps that build new files, one at a time, each file has its own figures from
    /// none to its length. The line does not name a file before its first figure has come.
    #[test]
    fn each_new_file_has_its_own_figures_while_it_is_built() {
        let now = Instant::now();
        let later = now + NAME_HOLD;
        for (stage, word) in [(Stage::Trial, "확인 중"), (Stage::Rebuild, "생성 중")] {
            let mut screen = a_run(now);
            // No file is named yet.
            let shown = told(&mut screen, [Event::Stage(stage), step(0, 3_000)], now);
            assert_eq!(line(&shown), ("", None), "{stage:?}");
            assert_eq!(screen.hear(&named("Map001.wz"), false), Due::Later, "{stage:?}");
            let first = format!("{word}: Map001.wz");
            let shown = told(&mut screen, [at(0, 2_000)], now);
            assert_eq!(line(&shown), (first.as_str(), of(0, 2_000)), "{stage:?}");
            let shown = told(&mut screen, [at(1_500, 2_000), step(1_500, 3_000)], now);
            assert_eq!(line(&shown), (first.as_str(), of(1_500, 2_000)), "{stage:?}");
            // Its figures are its own, not the step's.
            assert_eq!((shown.done, shown.total), (1_500, 3_000), "{stage:?}");
            let next = [at(2_000, 2_000), step(2_000, 3_000), named("Map002.wz"), at(0, 1_000), at(250, 1_000)];
            let shown = told(&mut screen, next, later);
            assert_eq!(line(&shown), (format!("{word}: Map002.wz").as_str(), of(250, 1_000)), "{stage:?}");
        }
    }

    /// A file an earlier run built is found built, and checked: it is whole. So is one of no
    /// length.
    #[test]
    fn a_file_found_built_is_shown_whole() {
        let now = Instant::now();
        let mut screen = a_run(now);
        let found = Event::Kept { name: "Base.wz".to_owned(), bytes: 4_096 };
        let shown = told(&mut screen, [Event::Stage(Stage::Rebuild), step(0, 10_000), found, step(4_096, 10_000)], now);
        assert_eq!(line(&shown), ("검사 중: Base.wz", of(4_096, 4_096)));
        assert_eq!(shown.worked, 0);
        let empty = Event::Kept { name: "Empty.wz".to_owned(), bytes: 0 };
        let shown = told(&mut screen, [empty], now + NAME_HOLD);
        assert_eq!(line(&shown), ("검사 중: Empty.wz", of(0, 0)));
        // And the build goes on with the first file it makes.
        let making = [named("Map001.wz"), at(0, 5_904), at(1_000, 5_904), step(5_096, 10_000)];
        let shown = told(&mut screen, making, now + NAME_HOLD * 2);
        assert_eq!(line(&shown), ("생성 중: Map001.wz", of(1_000, 5_904)));
    }

    /// While the line holds a name the engine has gone on from, that file is finished: its
    /// figures are its length, never those of a file the line does not name. Once it has been
    /// held long enough, the line goes to the file at work, with that file's figures.
    #[test]
    fn a_name_the_line_holds_has_its_file_finished_and_not_the_figures_of_the_next() {
        let now = Instant::now();
        let mut screen = a_run(now);
        let begun = [Event::Stage(Stage::Rebuild), named("Map001.wz"), at(0, 2_000), at(500, 2_000)];
        let shown = told(&mut screen, begun, now);
        assert_eq!(line(&shown), ("생성 중: Map001.wz", of(500, 2_000)));
        // The rest of it was never shown: the screen is told at a pace of its own.
        for event in [at(2_000, 2_000), named("Map002.wz"), at(0, 1_000), at(300, 1_000)] {
            screen.hear(&event, false);
        }
        screen.show(now + Duration::from_millis(80));
        assert_eq!(line(&screen.snapshot()), ("생성 중: Map001.wz", of(2_000, 2_000)));
        // And on to a third file, the line still holding the first.
        let third = [at(1_000, 1_000), named("Map003.wz"), at(0, 4_000), at(100, 4_000)];
        let shown = told(&mut screen, third, now + Duration::from_millis(160));
        assert_eq!(line(&shown), ("생성 중: Map001.wz", of(2_000, 2_000)));
        let shown = told(&mut screen, [at(200, 4_000)], now + NAME_HOLD);
        assert_eq!(line(&shown), ("생성 중: Map003.wz", of(200, 4_000)));
    }

    /// Another step takes the name off the line and its figures with it, held or not. The
    /// game's files are checked many at once, and new files are put in place whole: there,
    /// a file named has no figures.
    #[test]
    fn a_new_step_takes_the_name_and_its_figures_away_together() {
        let now = Instant::now();
        let soon = now + Duration::from_millis(80);
        let begun = [Event::Stage(Stage::Rebuild), named("Map001.wz"), at(500, 2_000)];
        let mut screen = a_run(now);
        let shown = told(&mut screen, begun.clone(), now);
        assert_eq!(line(&shown), ("생성 중: Map001.wz", of(500, 2_000)));
        let shown = told(&mut screen, [at(2_000, 2_000), step(2_000, 2_000), Event::Stage(Stage::Apply)], soon);
        assert_eq!((shown.step, line(&shown)), (Some(Step::Apply), ("", None)));
        let shown = told(&mut screen, [named("Map001.wz")], soon);
        assert_eq!(line(&shown), ("반영 중: Map001.wz", None));
        let shown = told(&mut screen, [Event::Placed { name: "Map001.wz".to_owned() }], soon);
        assert_eq!(line(&shown), ("반영 중: Map001.wz", None));

        // The line still holds a file the engine has gone on from as the step changes.
        let mut screen = a_run(now);
        told(&mut screen, begun, now);
        let shown = told(&mut screen, [at(2_000, 2_000), named("Map002.wz"), at(0, 1_000)], soon);
        assert_eq!(line(&shown), ("생성 중: Map001.wz", of(2_000, 2_000)));
        let shown = told(&mut screen, [Event::Stage(Stage::Apply)], soon);
        assert_eq!((shown.step, line(&shown)), (Some(Step::Apply), ("", None)));

        // A game file named in the check of the game files is told in turn, with no figures.
        let mut screen = a_run(now);
        assert_eq!(screen.hear(&Event::Stage(Stage::VerifyInstall), false), Due::Now);
        screen.show(now);
        assert_eq!(screen.hear(&named("Base.wz"), false), Due::InTurn);
        screen.show(now);
        let shown = told(&mut screen, [step(4_096, 1_000_000)], now);
        assert_eq!(line(&shown), ("검사 중: Base.wz", None));
        let shown = told(&mut screen, [Event::Stage(Stage::Trial)], now);
        assert_eq!(line(&shown), ("", None));
    }

    /// The immediate way puts the files of a round in place once they are built, under their
    /// names: each is whole as it goes in, at the length the patch gives it.
    #[test]
    fn a_file_put_in_place_ahead_of_the_others_is_shown_whole() {
        let now = Instant::now();
        let new = |name: &str, len| Entry { name: name.to_owned(), action: Action::Create { len, crc: 0 } };
        let plan = Plan {
            layout: mfp_engine::plan::Layout::Table,
            originals: Default::default(),
            entries: vec![new("Map001.wz", 2_000), new("Map002.wz", 1_000)],
            contents_len: 0,
            reach: Default::default(),
        };
        let mut screen = a_run(now);
        let built = [
            Event::Plan(Arc::new(plan)),
            Event::Stage(Stage::Rebuild),
            named("Map001.wz"),
            at(0, 2_000),
            at(2_000, 2_000),
            named("Map002.wz"),
            at(0, 1_000),
            at(1_000, 1_000),
        ];
        let shown = told(&mut screen, built, now);
        assert_eq!(line(&shown), ("생성 중: Map001.wz", of(2_000, 2_000)));
        assert_eq!(screen.hear(&named("Map001.wz"), false), Due::Later);
        let placed = |name: &str| Event::Placed { name: name.to_owned() };
        let shown = told(&mut screen, [placed("Map001.wz")], now + NAME_HOLD);
        assert_eq!(line(&shown), ("생성 중: Map001.wz", of(2_000, 2_000)));
        let shown = told(&mut screen, [named("Map002.wz"), placed("Map002.wz")], now + NAME_HOLD * 2);
        assert_eq!(line(&shown), ("생성 중: Map002.wz", of(1_000, 1_000)));
    }

    /// A run that is paused or fails says where it came to with the file it was on at that
    /// moment, held on the line or not, and its figures. Once the run has ended no file is
    /// being worked on; see [`Flow::end`].
    #[test]
    fn a_run_cut_short_says_the_file_it_was_on_with_its_figures() {
        let now = Instant::now();
        let mut screen = a_run(now);
        let shown = told(&mut screen, [Event::Stage(Stage::Rebuild), named("Map001.wz"), at(500, 2_000)], now);
        assert_eq!(line(&shown), ("생성 중: Map001.wz", of(500, 2_000)));
        for event in [at(2_000, 2_000), named("Map002.wz"), at(0, 1_000), at(300, 1_000)] {
            screen.hear(&event, false);
        }
        screen.settle();
        assert_eq!(line(&screen.snapshot()), ("생성 중: Map002.wz", of(300, 1_000)));
    }
}
