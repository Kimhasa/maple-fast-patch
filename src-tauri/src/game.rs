//! Starting the game, and opening the pages it is downloaded from.
//!
//! There are two ways to start it, and the user chooses one ([`StartWay`]). By Nexon Plug,
//! this app opens the address Nexon's own shortcut opens, and the rest is Nexon's. By the
//! launcher in the install folder, this app does the starting. The first is only for the
//! install Nexon's software knows, and only where it can be tried with some certainty (see
//! [`first_try`]): everywhere else the launcher starts the game, whatever was chosen. Where
//! Nexon Plug is missing, whoever pressed the button is led to install it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager, State};

use crate::desk::update;
use crate::launcher::{Ended, Launcher, Started};
use crate::records::{install_dir, is_registered_install};
use crate::rights::elevated;
use crate::settings::{Settings, StartWay};
use crate::shell::{self, NexonSoftware, Shell, open_page, page_opened};
use crate::signed::{Held, Unvouched, in_its_folder, plain, vouched};
use crate::state::{Patcher, Site};
#[cfg(windows)]
use crate::wide::to_wide;
use crate::wording::{NEEDS_NEXON_PLUG, NO_FOLDER, drive_letter, not_the_games_folder};

/// How long the launcher is given to come up before this app goes, where it is set to go
/// once it has started the game.
const COMES_UP: Duration = Duration::from_millis(1500);

/// How long the button rests once the start was handed to Nexon Game Manager, which is to
/// install Nexon Plug first: the installer is fetched, Windows asks for administrator rights,
/// and Nexon Plug may ask for a login before the game comes up. Pressed again meanwhile, the
/// manager would only begin over.
const INSTALLS: Duration = Duration::from_secs(60);

/// Starts the game of `site`, for the button and for the app starting it by itself
/// (`by_itself`). With the game started, the app goes when the user wants that.
///
/// A start that was handed to Nexon's software is over for this app with that: nothing says
/// whether the game came up, or that somebody has to log in first.
///
/// The launcher that is started from the install folder asks once more before it starts
/// the game, in a dialog of its own. That is answered for the user; see
/// [`Started::answer`]. The app does not go before that is settled one way or the other,
/// which is well under a minute at the most.
pub(crate) fn start_game(app: &AppHandle, patcher: &Patcher, site: &Site, by_itself: bool) -> Result<(), String> {
    // Read before the start, which may take a while: nobody waits for the settings meanwhile.
    let way = patcher.settings.lock().unwrap().start_way;
    let (started_with, installs) = match launch(site, way, by_itself, elevated(), shell::of(app).as_ref())? {
        Begun::Game(started_with) => (started_with, false),
        Begun::Installing => (None, true),
        // Nothing was started: the app stays, and the button is there for the next press.
        Begun::NexonPlugPage => return Ok(()),
    };
    // It is not started a second time by itself, and the button rests for a moment.
    update(app, patcher, site, |flow| {
        if installs { flow.launched_for(Instant::now(), INSTALLS) } else { flow.launched(Instant::now()) }
    });
    let leaves = patcher.settings.lock().unwrap().exit_after_start && patcher.running().is_none();
    if started_with.is_none() && !leaves {
        return Ok(());
    }
    let (app, place, started) = (app.clone(), patcher.place(site), Instant::now());
    std::thread::spawn(move || {
        let patcher = app.state::<Patcher>();
        if let Some(started_with) = started_with {
            let ended = started_with.answer();
            if let Some(site) = place.and_then(|place| patcher.sites.get(place)) {
                site.log(&ended.line());
            }
        }
        // The launcher gets a moment to come up before this window goes.
        std::thread::sleep(COMES_UP.saturating_sub(started.elapsed()));
        if goes(leaves, patcher.settings.lock().unwrap().exit_after_start, patcher.running().is_some()) {
            app.exit(0);
        }
    });
    Ok(())
}

/// Whether the app goes now that it has started the game: `set` says that it was set to
/// when the game was started, `still_set` that it still is, and `run_at_work` that a patch
/// run is at work by now.
///
/// The app may be twenty seconds behind the start by the time it gets here. Whoever has
/// switched the setting off since does not want it to go, and a run that was begun since is
/// not cut off for it.
fn goes(set: bool, still_set: bool, run_at_work: bool) -> bool {
    set && still_set && !run_at_work
}

/// Starts the game of the client the page calls `server`.
#[tauri::command(async)]
pub(crate) fn launch_game(app: AppHandle, patcher: State<Patcher>, server: String) -> Result<(), String> {
    let site = patcher.site_named(&server).ok_or(NO_FOLDER)?;
    start_game(&app, &patcher, site, false)
}

/// What is tried first when the game is to be started.
#[derive(Debug, PartialEq, Eq)]
enum First {
    /// The address Nexon's own software answers to, which starts the game by Nexon Plug.
    Address,
    /// The same address, where Nexon Plug is not there: Nexon Game Manager installs it first.
    AddressToInstall,
    /// Nothing: nothing on this PC answers the address, and the user is shown where Nexon Plug
    /// is installed from.
    InstallPlug,
    /// The launcher in the install folder, as before there was a choice; see
    /// [`way_to_start`].
    AsEver,
}

/// What is tried first, with `way` as the way the user chose. `by_itself` says that the app
/// starts the game with nobody at the PC, `known` that the folder is the one Nexon's software
/// starts (see [`known`]), and `nexon` what of Nexon's software is on this PC.
///
/// The address starts the game Nexon's software knows, whatever folder is on the screen: for
/// any other folder the launcher starts the one that is shown. Without Nexon Plug, whoever
/// pressed the button is led to it, which is what they chose: Nexon Game Manager installs it
/// when it is given the address, and where the manager is missing too, the page Nexon Plug
/// is installed from opens. With nobody there neither helps (the installer waits for
/// Windows' prompt, and Nexon Plug for a login), and the launcher starts the game.
///
/// Whether this app runs with administrator rights makes no difference here: it never opens
/// the address with them (see [`crate::shell`]).
///
/// Windows is only asked what matters, and with the launcher chosen nothing at all.
fn first_try(way: StartWay, by_itself: bool, known: bool, nexon: &dyn Fn() -> NexonSoftware) -> First {
    if way == StartWay::Launcher || !known {
        return First::AsEver;
    }
    match nexon() {
        NexonSoftware::Plug => First::Address,
        _ if by_itself => First::AsEver,
        NexonSoftware::ManagerOnly => First::AddressToInstall,
        NexonSoftware::NoManager => First::InstallPlug,
    }
}

/// Whether `dir` is the folder Nexon's software itself starts the game from, of a client
/// this app was tried on: the registry has to name it, and not only the app to have found it.
///
/// In a build for trying the app out that was told what of Nexon's software is there, a
/// made-up install goes for one.
fn known(site: &Site, dir: &Path) -> bool {
    !site.untried() && (site.nexon_software_stood_in() || (is_registered_install(site, dir) && site.recorded()))
}

/// Whether the app needs administrator rights for what `settings` have it do by itself: start
/// the game with nobody there to answer Windows' prompt, by the launcher. A start by Nexon
/// Plug never gets this app's rights, so none are asked for where a game would be started so.
///
/// Where the game is not found yet, the launcher is what may have to start it. So it is where
/// Nexon Plug is not there yet: with nobody there, the app does not have it installed (see
/// [`first_try`]).
pub(crate) fn needs_rights(patcher: &Patcher, settings: &Settings) -> bool {
    let by_address = |site: &Site| {
        install_dir(site).is_some_and(|dir| known(site, &dir)) && site.nexon_software() == NexonSoftware::Plug
    };
    settings.auto_start && !(settings.start_way == StartWay::NexonPlug && patcher.sites.iter().any(by_address))
}

/// How the game in an install folder is started, where Nexon Plug does not start it.
#[derive(Debug, PartialEq, Eq)]
enum Start {
    /// With the launcher that sits in the install folder.
    Launcher,
    /// The way Nexon's desktop shortcut starts it, by the address Nexon's own software
    /// answers to.
    Shortcut,
    /// Not at all: there is nothing to start it with.
    Nothing,
    /// Not at all: there is only the address, and this app runs with administrator rights.
    Unchecked,
}

/// How the game in an install folder is to be started: `has_launcher` says whether the
/// folder holds the client's launcher, `registered` whether it is the folder the Nexon
/// installer registered, of a client whose shortcut is known to work, and `elevated`
/// whether this app runs with administrator rights.
///
/// This is the whole of the 게임 런처 way, and what is left of the other one where Nexon Plug
/// is not to start the game.
///
/// Nexon's shortcut starts the install that is registered, whatever folder is on the
/// screen. So it is for that folder and no other: for a copy, or for an install that was
/// made up to try the app out, it would start another game than the one that is shown.
///
/// With administrator rights the app starts a launcher it has checked (see
/// [`crate::signed`]) and nothing else. An address is answered by whatever program is set
/// down for it on this PC, which any program of the user's can change and nothing here can
/// check: that program would be handed the rights.
fn way_to_start(has_launcher: bool, registered: bool, elevated: bool) -> Start {
    match (has_launcher, registered) {
        (true, _) => Start::Launcher,
        (false, true) if elevated => Start::Unchecked,
        (false, true) => Start::Shortcut,
        (false, false) => Start::Nothing,
    }
}

/// The kinds of drive, as Windows numbers them (`GetDriveTypeW`), that are part of this PC:
/// one that can be taken out, one that cannot, and one that is kept in memory. A drive
/// letter that stands for a folder another computer shares is none of them.
const DRIVES_OF_THIS_PC: [u32; 3] = [2, 3, 6];

/// Whether what really is at `real` is on a drive of this PC. `kind_of` says which kind of
/// drive Windows takes a drive letter (`C:`) for. A path without a drive letter is that of
/// a folder another computer shares.
fn on_this_pc(real: &Path, kind_of: &dyn Fn(&str) -> u32) -> bool {
    drive_letter(real).is_some_and(|drive| DRIVES_OF_THIS_PC.contains(&kind_of(&drive)))
}

/// Which kind of drive Windows takes the drive letter `drive` (`C:`) for.
fn drive_kind(drive: &str) -> u32 {
    #[cfg(windows)]
    {
        let root = to_wide(format!("{drive}\\"));
        // SAFETY: the pointer is to a NUL-terminated buffer that outlives the call.
        unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) }
    }
    #[cfg(not(windows))]
    {
        let _ = drive;
        0
    }
}

/// What is said when the game's launcher could not be started, whatever kept it.
const NOT_STARTED: &str = "게임 런처를 실행하지 못했습니다.";

/// Whether the game in `dir` may be started, for the client of `site`: asked at the moment
/// it is to be started, not taken from what a look found some seconds before.
///
/// The folder has to be this client's game folder, and what is started has to be on this
/// PC, by where its path really leads. This app starts no program that another computer
/// hands it over the network, whatever the folder it lies in is called.
fn may_start(site: &Site, dir: &Path) -> Result<(), String> {
    if !site.programs().check_install_dir(dir).is_empty() {
        return Err(not_the_games_folder(site.client.title));
    }
    let launcher = dir.join(site.client.launcher);
    let started = if launcher.is_file() { launcher.as_path() } else { dir };
    if !started.canonicalize().is_ok_and(|real| on_this_pc(&real, &drive_kind)) {
        site.log("not starting the game: its folder is not on a drive of this PC");
        return Err(NOT_STARTED.to_owned());
    }
    Ok(())
}

/// What came of starting the game.
enum Begun {
    /// It was started, or its start was handed on. With what was started, where Windows says
    /// which process that is: the dialog a launcher opens with is then answered for the user.
    /// Of a start by Nexon Plug there is nothing to hand on.
    Game(Option<Started>),
    /// Its start was handed on to Nexon Game Manager, which is to install Nexon Plug first.
    Installing,
    /// It was not: whoever pressed the button was shown where Nexon Plug is installed from.
    NexonPlugPage,
}

/// Starts the game the way the user chose, `way`, where that can be done, and by the launcher
/// where it cannot; see [`first_try`]. `elevated` says whether this app runs with
/// administrator rights, and `shell` is what opens an address.
///
/// The address is opened once. Where that fails, the launcher starts the game, and where the
/// folder has none, the game's page opens: the way without a choice would open the address
/// again there.
///
/// Without Nexon Plug, the address is opened all the same for whoever pressed the button:
/// Nexon Game Manager installs Nexon Plug first. Without the manager either, they get the page
/// Nexon Plug is installed from and no word from this app: the page says what it is for. Only
/// where the page does not open either are they told what is missing.
///
/// A page is opened as [`page_opened`] opens one: unlike the address, by this app itself
/// where it has administrator rights and the desktop cannot be asked.
fn launch(site: &Site, way: StartWay, by_itself: bool, elevated: bool, shell: &dyn Shell) -> Result<Begun, String> {
    let dir = install_dir(site).ok_or(NO_FOLDER)?;
    may_start(site, &dir)?;
    // What a start by Nexon Plug takes. The log says which of it is missing, where that way
    // was chosen; with the launcher chosen none of it is looked into.
    let given = |given: bool, without: &str| {
        if !given {
            site.log(&format!("not starting the game by Nexon Plug: {without}"));
        }
        given
    };
    let known =
        way == StartWay::NexonPlug && given(known(site, &dir), "it is not known to start the game in this folder");
    let nexon = || {
        let nexon = site.nexon_software();
        match nexon {
            NexonSoftware::Plug => {}
            NexonSoftware::ManagerOnly => site.log("Nexon Plug is not on this PC, and Nexon Game Manager is"),
            NexonSoftware::NoManager => site.log("Nexon Game Manager is not on this PC"),
        }
        nexon
    };
    let first = first_try(way, by_itself, known, &nexon);
    match first {
        First::Address | First::AddressToInstall => match shell.open(&site.client.launch_url(), elevated) {
            Ok(()) => {
                site.log("handed the start to Nexon's software");
                Ok(if first == First::AddressToInstall { Begun::Installing } else { Begun::Game(None) })
            }
            Err(why) => {
                site.log(&format!("could not hand the start to Nexon's software: {why}"));
                if dir.join(site.client.launcher).is_file() {
                    as_ever(site, &dir, elevated, shell).map(Begun::Game)
                } else {
                    open_game_page(site, elevated, shell).map(Begun::Game)
                }
            }
        },
        First::InstallPlug => match page_opened(shell, mfp_kms::NEXON_PLUG_PAGE, elevated) {
            Ok(()) => {
                site.log("opened the page Nexon Plug is installed from");
                Ok(Begun::NexonPlugPage)
            }
            Err(why) => {
                site.log(&format!("could not open the page Nexon Plug is installed from: {why}"));
                Err(NEEDS_NEXON_PLUG.to_owned())
            }
        },
        First::AsEver => as_ever(site, &dir, elevated, shell).map(Begun::Game),
    }
}

/// Starts the game with the launcher that sits in the install folder `dir`. Falls back to
/// the way Nexon's desktop shortcut starts it when the folder has no launcher.
fn as_ever(site: &Site, dir: &Path, elevated: bool, shell: &dyn Shell) -> Result<Option<Started>, String> {
    let launcher = dir.join(site.client.launcher);
    // What Nexon's software does with the address of a client this app was never tried on
    // is not known. Nothing is guessed there: such a client is started by its own launcher
    // or not at all.
    let by_shortcut = is_registered_install(site, dir) && !site.untried();
    match way_to_start(launcher.is_file(), by_shortcut, elevated) {
        Start::Launcher => start_launcher(site, dir, elevated),
        Start::Shortcut => shell
            .open(&site.client.launch_url(), elevated)
            .map(|()| None)
            .or_else(|_| open_game_page(site, elevated, shell)),
        Start::Nothing => Err("게임 런처를 찾을 수 없습니다.".to_owned()),
        Start::Unchecked => {
            site.log("not starting the game with administrator rights: the folder has no launcher to check");
            Err(NOT_STARTED.to_owned())
        }
    }
}

/// Opens the game's page on nexon.com, from which it can be started: what is left where
/// neither its address could be opened nor a launcher is there.
fn open_game_page(site: &Site, elevated: bool, shell: &dyn Shell) -> Result<Option<Started>, String> {
    page_opened(shell, site.client.game_page, elevated)
        .map(|()| None)
        .map_err(|_| "게임 실행 페이지를 열 수 없습니다.".to_owned())
}

/// Starts the launcher that sits in the install folder `dir`, and hands on the process
/// that was started.
///
/// An app that runs with administrator rights (`elevated`) hands them on to it, so it
/// starts only the launcher Windows vouches for as Nexon's; see [`start_vouched`]. Without
/// them the launcher is started as it is, and runs with the user's own rights.
///
/// A launcher that asks for more rights than this app runs with is not started so: Windows
/// asks the user first, and what then runs with those rights takes no messages from this
/// app, so that its dialog could not be answered. For a launcher Windows vouches for, a
/// copy of this app is started with the rights instead, by the same prompt, which starts
/// the launcher and answers its dialog; see [`start_helper`]. Any other launcher is started
/// the way a double click starts it, and its dialog is the user's to answer. The log says
/// which way it went.
fn start_launcher(site: &Site, dir: &Path, elevated: bool) -> Result<Option<Started>, String> {
    let name = site.client.launcher;
    if elevated {
        return start_vouched(name, dir).map(|launcher| launcher.map(Started::Launcher)).map_err(|why| {
            if let Some(why) = why {
                site.log(&format!("not starting the launcher with administrator rights: {}", why.line()));
            }
            NOT_STARTED.to_owned()
        });
    }
    let launcher = dir.join(name);
    match std::process::Command::new(&launcher).current_dir(dir).spawn() {
        Ok(child) => Ok(Some(Started::Launcher(Launcher::spawned(child)))),
        Err(err) if err.raw_os_error() == Some(ELEVATION_REQUIRED) => match checked(name, dir) {
            Ok(_) => {
                site.log(
                    "the launcher asks for administrator rights: started by a copy of this app that is given them",
                );
                start_helper(site, dir)
            }
            Err(why) => {
                let why = why.line();
                site.log(&format!(
                    "the launcher asks for administrator rights, and {why}: started through Windows' own prompt"
                ));
                open_in_folder(&launcher, dir).map(|launcher| launcher.map(Started::Launcher))
            }
        },
        Err(_) => Err(NOT_STARTED.to_owned()),
    }
}

/// The launcher called `name` in `dir`, checked and held: the file, the path it is started
/// by, and the folder it is started in. Why not, where Windows does not vouch for it.
///
/// The file is opened once and held from then on, so that nobody changes it, removes it or
/// renames it or a folder above it (see [`Held`]). What is held is asked where it really
/// is: it has to lie in the folder itself under the launcher's name, on a drive of this PC,
/// and a file that a link leads to does not. Its signature is checked by that open file.
fn checked(name: &str, dir: &Path) -> Result<(Held, PathBuf, PathBuf), Unvouched> {
    let unreadable = |err: std::io::Error| Unvouched::CheckFailed(err.raw_os_error().map_or(0, |error| error as u32));
    let held = Held::open(&dir.join(name)).map_err(unreadable)?;
    let folder = dir.canonicalize().map_err(unreadable)?;
    let here = in_its_folder(held.real(), &folder, name) && on_this_pc(held.real(), &drive_kind);
    let (program, folder) =
        here.then(|| plain(held.real()).zip(plain(&folder))).flatten().ok_or(Unvouched::Elsewhere)?;
    vouched(true, || held.signature())?;
    Ok((held, program, folder))
}

/// Starts the launcher called `name` in `dir` for an app that runs with administrator
/// rights: only where Windows vouches that the file is Nexon's, and that very file. Why
/// not, where it is not started for what the check came to; `None` where Windows did not
/// start what was checked.
///
/// The file is checked and held ([`checked`]), and then started by the path it really has
/// while it is still held: what Windows starts is what was checked. The launcher's dialog
/// is answered in the process that was started so, and in no other.
fn start_vouched(name: &str, dir: &Path) -> Result<Option<Launcher>, Option<Unvouched>> {
    let (held, program, folder) = checked(name, dir)?;
    let started = std::process::Command::new(&program).current_dir(&folder).spawn();
    // Windows has the file open itself by now, or has not started it.
    drop(held);
    started.map(|child| Some(Launcher::spawned(child))).map_err(|_| None)
}

/// What Windows says when a program is started that asks for more rights than the one
/// starting it has (`ERROR_ELEVATION_REQUIRED`).
const ELEVATION_REQUIRED: i32 = 740;

/// What a copy of the app that is started to start a launcher is told: the client whose
/// launcher it is, by what the client goes by (`--press-launcher=live`), and the folder
/// the launcher is in.
const PRESS: &str = "--press-launcher=";
const FOLDER: &str = "--folder=";

/// Starts a copy of this app with administrator rights that starts the launcher in `dir`
/// and answers its dialog. Windows asks the user first, as it would for the launcher
/// itself. Hands on that copy; none where the user said no to the prompt, which is not an
/// error worth a message.
///
/// The copy takes nothing on trust from whoever started it: it checks the launcher itself
/// before it starts it; see [`asked_to_press`].
fn start_helper(site: &Site, dir: &Path) -> Result<Option<Started>, String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_CANCELLED};
        use windows_sys::Win32::UI::Shell::{
            SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        use crate::launcher::Helper;
        let Ok(program) = std::env::current_exe() else { return Err(NOT_STARTED.to_owned()) };
        let told = [format!("{PRESS}{}", site.client.server.key()), format!("{FOLDER}{}", dir.display())];
        let (program, told, verb) = (to_wide(program), to_wide(crate::rights::command_line(&told)), to_wide("runas"));
        // SAFETY: the structure is plain data, and every bit pattern of it is valid.
        let mut asked: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        asked.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        // The process is handed over, the call returns when it has been started, and it
        // shows nothing of its own when it has not.
        asked.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        (asked.lpVerb, asked.lpFile, asked.lpParameters) = (verb.as_ptr(), program.as_ptr(), told.as_ptr());
        asked.nShow = SW_SHOWNORMAL;
        // SAFETY: every pointer is to a NUL-terminated buffer that outlives the call.
        if unsafe { ShellExecuteExW(&mut asked) } == 0 {
            let error = std::io::Error::last_os_error().raw_os_error().map_or(0, |error| error as u32);
            return match error {
                ERROR_CANCELLED | ERROR_ACCESS_DENIED => Ok(None),
                _ => Err(NOT_STARTED.to_owned()),
            };
        }
        // SAFETY: the handle is the one Windows has just handed over, and nothing else has it.
        Ok(unsafe { Helper::handed_over(asked.hProcess) }.map(Started::Helper))
    }
    #[cfg(not(windows))]
    {
        let _ = (site, dir, PRESS, FOLDER);
        Err("Windows에서만 실행할 수 있습니다.".into())
    }
}

/// What a copy of the app does that was started to start a launcher with administrator
/// rights: `arguments` are those it was started with. `None` where they ask for no such
/// thing, which is every other start of the app. Otherwise how it ended, which is all the
/// copy is there for: it opens no window and is gone with that as what it ends with.
///
/// Anybody can start the app with these arguments, and Windows' prompt then asks the user
/// in this app's name. So the copy does one thing with the rights and takes nobody's word
/// for it: it starts the launcher of a client it knows, from the folder it is told, only
/// where Windows vouches that the file is Nexon's ([`start_vouched`]), and presses the one
/// button of that launcher's own dialog ([`Launcher::answer`]).
pub(crate) fn asked_to_press(arguments: &[String]) -> Option<Ended> {
    let said = |what: &str| arguments.iter().find_map(|argument| argument.strip_prefix(what));
    let client = said(PRESS)?;
    let pressed = || {
        let client = [&mfp_kms::LIVE, &mfp_kms::TEST].into_iter().find(|known| known.server.key() == client)?;
        let dir = said(FOLDER).filter(|folder| !folder.is_empty()).map(PathBuf::from)?;
        let launcher = start_vouched(client.launcher, &dir).ok()??;
        Some(launcher.answer())
    };
    Some(pressed().unwrap_or(Ended::NotStarted))
}

/// Starts `program` the way a double click does, with `folder` as its working folder.
/// Windows asks for administrator rights itself when the program needs them. Hands on the
/// process it started, where Windows says which it is; none where the user said no to the
/// prompt, which is not an error worth a message.
fn open_in_folder(program: &Path, folder: &Path) -> Result<Option<Launcher>, String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_CANCELLED};
        use windows_sys::Win32::UI::Shell::{
            SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let (program, folder, verb) = (to_wide(program), to_wide(folder), to_wide("open"));
        // SAFETY: the structure is plain data, and every bit pattern of it is valid.
        let mut asked: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        asked.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        // The process is handed over, and the call returns when it has been started.
        asked.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        (asked.lpVerb, asked.lpFile, asked.lpDirectory) = (verb.as_ptr(), program.as_ptr(), folder.as_ptr());
        asked.nShow = SW_SHOWNORMAL;
        // SAFETY: every pointer is to a NUL-terminated buffer that outlives the call.
        if unsafe { ShellExecuteExW(&mut asked) } == 0 {
            let error = std::io::Error::last_os_error().raw_os_error().map_or(0, |error| error as u32);
            return match error {
                ERROR_CANCELLED | ERROR_ACCESS_DENIED => Ok(None),
                _ => Err(NOT_STARTED.to_owned()),
            };
        }
        // SAFETY: the handle is the one Windows has just handed over, and nothing else has it.
        Ok(unsafe { Launcher::handed_over(asked.hProcess) })
    }
    #[cfg(not(windows))]
    {
        let _ = (program, folder);
        Err("Windows에서만 실행할 수 있습니다.".into())
    }
}

/// Opens the official page that offers the game's installer, for when the game is not
/// installed.
#[tauri::command(async)]
pub(crate) fn open_download_page(app: AppHandle, patcher: State<Patcher>, server: String) -> Result<(), String> {
    let failed = || "다운로드 페이지를 열 수 없습니다.".to_owned();
    let site = patcher.site_named(&server).ok_or_else(failed)?;
    open_page(&app, site.client.download_page).map_err(|_| failed())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::StandIns;
    use crate::made::Registered;
    use crate::scratch::Scratch;

    /// The game is started from the folder as it is at that moment. A folder that has
    /// stopped being the client's game folder since it was last looked at is not started
    /// from, whatever program lies in it under the launcher's name.
    #[test]
    fn the_game_is_only_started_from_a_folder_that_is_the_clients_game_folder_at_that_moment() {
        let scratch = Scratch::new("may-start");
        let site = Site::of(&mfp_kms::LIVE, scratch.0.join("data"), StandIns::default(), Registered::nowhere());
        let dir = scratch.0.join("game");
        std::fs::create_dir_all(dir.join("Data")).unwrap();
        std::fs::write(dir.join("GameLauncher.exe"), b"a launcher").unwrap();
        assert_eq!(may_start(&site, &dir), Err("메이플스토리 설치 경로가 아닙니다.".to_owned()));
        // The other client's folder is none of this client's either.
        std::fs::write(dir.join("MapleStoryT.exe"), b"the test world").unwrap();
        assert!(may_start(&site, &dir).is_err());

        std::fs::write(dir.join("MapleStory.exe"), b"the game").unwrap();
        assert_eq!(may_start(&site, &dir), Ok(()));
        // Without a launcher it is the folder itself that has to be on this PC.
        std::fs::remove_file(dir.join("GameLauncher.exe")).unwrap();
        assert_eq!(may_start(&site, &dir), Ok(()));
        // The game was removed since.
        std::fs::remove_file(dir.join("MapleStory.exe")).unwrap();
        assert!(may_start(&site, &dir).is_err());
    }

    #[test]
    fn nothing_is_started_from_a_folder_another_computer_shares() {
        let kinds = |drive: &str| match drive {
            "C:" | "D:" => 3,
            "E:" => 2,
            "R:" => 6,
            // A drive letter that stands for a share, a disc, and a letter no drive has.
            "Z:" => 4,
            "F:" => 5,
            _ => 1,
        };
        // As Windows gives the path a folder really has, and as a path is usually written.
        for local in [r"\\?\C:\Nexon\Maple\GameLauncher.exe", r"D:\Games\Maple", r"E:\Maple", r"R:\Maple"] {
            assert!(on_this_pc(Path::new(local), &kinds), "{local}");
        }
        let shared = [
            r"\\?\UNC\nas\games\Maple\GameLauncher.exe",
            r"\\nas\games\Maple",
            r"Z:\Maple\GameLauncher.exe",
            r"\\?\Z:\Maple",
            r"F:\Maple",
            r"Q:\Maple",
        ];
        for elsewhere in shared {
            assert!(!on_this_pc(Path::new(elsewhere), &kinds), "{elsewhere}");
        }
        // What Windows itself says of the drive this test runs on.
        let here = std::env::temp_dir().canonicalize().unwrap();
        assert!(on_this_pc(&here, &drive_kind));
    }

    /// Set to go once the game is started, the app goes when the launcher's dialog is
    /// settled, which may be twenty seconds on. What has become of the setting and of the
    /// app's one run by then counts.
    #[test]
    fn the_app_goes_after_the_start_only_while_it_is_still_set_to_and_no_run_is_at_work() {
        assert!(goes(true, true, false));
        // Not set when the game was started: switching it on afterwards is for the next start.
        assert!(!goes(false, true, false) && !goes(false, false, false));
        // Switched off since.
        assert!(!goes(true, false, false));
        // A run was begun since: it is not cut off.
        assert!(!goes(true, true, true) && !goes(true, false, true));
        // A launcher that is quick is still given its moment to come up.
        assert_eq!(COMES_UP, Duration::from_millis(1500));
    }

    #[test]
    fn a_folder_with_its_launcher_is_started_by_that_launcher() {
        for elevated in [false, true] {
            assert_eq!(way_to_start(true, true, elevated), Start::Launcher);
            // A copy, or a made-up install with its stand-in for the launcher.
            assert_eq!(way_to_start(true, false, elevated), Start::Launcher);
        }
    }

    #[test]
    fn nexons_shortcut_is_for_the_registered_install_and_for_no_other_folder() {
        assert_eq!(way_to_start(false, true, false), Start::Shortcut);
        // Whatever the folder holds, the address is not opened for it unless it is the
        // registered one: a folder without a launcher is then not started at all.
        for (has_launcher, elevated) in [(true, false), (false, false), (true, true), (false, true)] {
            assert_ne!(way_to_start(has_launcher, false, elevated), Start::Shortcut);
        }
        assert_eq!(way_to_start(false, false, false), Start::Nothing);
        assert_eq!(way_to_start(false, false, true), Start::Nothing);
    }

    /// With administrator rights the app starts a launcher it has checked, and nothing
    /// else: whatever answers to Nexon's address would be handed the rights unchecked. This
    /// is the launcher's way. With Nexon Plug chosen the address may be opened all the same,
    /// by the desktop, whatever rights that has, and never by this app; see
    /// [`a_raised_app_never_opens_the_games_address_itself`].
    #[test]
    fn with_administrator_rights_the_game_is_never_started_by_its_address() {
        assert_eq!(way_to_start(false, true, true), Start::Unchecked);
        for (has_launcher, registered) in [(true, true), (true, false), (false, true), (false, false)] {
            assert_ne!(way_to_start(has_launcher, registered, true), Start::Shortcut);
        }
    }

    /// With administrator rights, a file that is only called like the launcher is not
    /// started: not one that nobody signed, not one that cannot be held for the check, and
    /// not where there is none. What is tried here is no program, so that nothing could
    /// start even if the check let it through.
    #[cfg(windows)]
    #[test]
    fn with_administrator_rights_a_launcher_windows_does_not_vouch_for_is_not_started() {
        let scratch = Scratch::new("vouched-start");
        let site = Site::of(&mfp_kms::LIVE, scratch.0.join("data"), StandIns::default(), Registered::nowhere());
        let dir = scratch.0.join("game");
        std::fs::create_dir_all(&dir).unwrap();
        let refused = |dir: &Path| start_vouched(site.client.launcher, dir).err().flatten();
        // No launcher in the folder, and no folder.
        assert_eq!(refused(&dir), Some(Unvouched::CheckFailed(2)));
        assert_eq!(refused(&scratch.0.join("missing")), Some(Unvouched::CheckFailed(3)));

        let launcher = dir.join("GameLauncher.exe");
        std::fs::write(&launcher, b"a launcher").unwrap();
        let why = refused(&dir);
        assert!(matches!(why, Some(Unvouched::NotSigned | Unvouched::CheckFailed(_))), "{why:?}");
        // What the user is told is the one sentence, whatever kept the launcher from starting.
        assert_eq!(start_launcher(&site, &dir, true).err(), Some("게임 런처를 실행하지 못했습니다.".to_owned()));

        // Somebody has it open for writing and could change it after the check.
        let writer = std::fs::OpenOptions::new().write(true).open(&launcher).unwrap();
        assert_eq!(refused(&dir), Some(Unvouched::CheckFailed(32)));
        drop(writer);
    }

    /// The copy that is started to start a launcher does so only when it is told a client
    /// it knows and a folder, and never starts a file Windows does not vouch for. What is
    /// tried here is no program, so that nothing could start even if the check let it
    /// through.
    #[cfg(windows)]
    #[test]
    fn a_copy_started_for_the_launcher_starts_nothing_but_a_launcher_windows_vouches_for() {
        let told = |arguments: &[&str]| {
            asked_to_press(&arguments.iter().map(|argument| (*argument).to_owned()).collect::<Vec<_>>())
        };
        // Every other start of the app is not such a copy, whatever else it is told.
        assert_eq!(told(&[]), None);
        assert_eq!(told(&["--replaces=1", r"--data=E:\old", r"--folder=C:\game", "--game-due=live"]), None);
        // Without a folder there is nothing to start.
        assert_eq!(told(&["--press-launcher=live"]), Some(Ended::NotStarted));
        assert_eq!(told(&["--press-launcher=live", "--folder="]), Some(Ended::NotStarted));

        let scratch = Scratch::new("copy-for-the-launcher");
        let dir = scratch.0.join("game");
        std::fs::create_dir_all(&dir).unwrap();
        for launcher in ["GameLauncher.exe", "GameLauncherT.exe", "other.exe"] {
            std::fs::write(dir.join(launcher), b"a launcher").unwrap();
        }
        let folder = format!("--folder={}", dir.display());
        // A client there is none of, a program by its path, and a file that is only called
        // like the launcher: none is started.
        assert_eq!(told(&["--press-launcher=other", &folder]), Some(Ended::NotStarted));
        assert_eq!(told(&["--press-launcher=", &folder]), Some(Ended::NotStarted));
        assert_eq!(told(&[r"--press-launcher=..\game\other.exe", &folder]), Some(Ended::NotStarted));
        assert_eq!(told(&["--press-launcher=live", &folder]), Some(Ended::NotStarted));
        assert_eq!(told(&["--press-launcher=test", &folder]), Some(Ended::NotStarted));
    }

    /// The desktop of a made-up PC: takes down what it is asked to open and opens nothing.
    struct Asked {
        /// Whatever is to be opened fails to.
        fails: bool,
        /// Each address that was to be opened, and whether by the desktop (`true`) or by the
        /// app itself.
        opened: std::cell::RefCell<Vec<(String, bool)>>,
    }

    impl Asked {
        fn new(fails: bool) -> Asked {
            Asked { fails, opened: std::cell::RefCell::default() }
        }

        /// The addresses it was asked to open so far, in that order.
        fn addresses(&self) -> Vec<String> {
            self.opened.borrow().iter().map(|(address, _)| address.clone()).collect()
        }
    }

    impl Shell for Asked {
        fn open(&self, address: &str, by_desktop: bool) -> Result<(), String> {
            self.opened.borrow_mut().push((address.to_owned(), by_desktop));
            if self.fails { Err("made up to fail".to_owned()) } else { Ok(()) }
        }
    }

    /// How a web page that does not open was tried by an app that is `elevated`: one with
    /// administrator rights asks the desktop, and then opens it itself.
    fn tried(page: &str, elevated: bool) -> Vec<(String, bool)> {
        let by = if elevated { vec![true, false] } else { vec![false] };
        by.into_iter().map(|by_desktop| (page.to_owned(), by_desktop)).collect()
    }

    const ADDRESS: &str = "ngm://launch/ -mode:pluglaunch -game:589825 -locale:KR -publisher:NexonKorea";
    const PLUG_PAGE: &str = "https://nexonplug.nexon.com/kr";
    const GAME_PAGE: &str = "https://maplestory.nexon.com/";

    /// A made-up game folder of `client` called `name`, with its launcher or without one.
    /// The launcher is a text: an app with administrator rights turns it down before anything
    /// is started. So the tests that get as far as the launcher have such an app, and see by
    /// [`NOT_STARTED`] that they got there.
    fn game_of(client: &mfp_kms::Client, scratch: &Scratch, name: &str, launcher: bool) -> PathBuf {
        let dir = scratch.0.join(name);
        std::fs::create_dir_all(dir.join("Data")).unwrap();
        std::fs::write(dir.join(client.game_program), b"the game").unwrap();
        if launcher {
            std::fs::write(dir.join(client.launcher), b"a launcher").unwrap();
        }
        dir
    }

    /// The live game's site on a PC with that registry.
    fn live(scratch: &Scratch, registry: Box<Registered>) -> Site {
        Site::of(&mfp_kms::LIVE, scratch.0.join("data"), StandIns::default(), registry)
    }

    /// How a start ended, for a test to compare.
    #[derive(Debug, PartialEq, Eq)]
    enum End {
        /// The start was handed on, and nothing is left to watch.
        HandedOn,
        /// The start was handed on to Nexon Game Manager, which installs Nexon Plug first.
        Installing,
        /// Nothing was started, and the page Nexon Plug is installed from was opened.
        Page,
        /// Nothing was started, and this is said.
        Said(String),
    }

    fn ended(begun: Result<Begun, String>) -> End {
        match begun {
            Ok(Begun::Game(None)) => End::HandedOn,
            Ok(Begun::Game(Some(_))) => panic!("a program was started"),
            Ok(Begun::Installing) => End::Installing,
            Ok(Begun::NexonPlugPage) => End::Page,
            Err(said) => End::Said(said),
        }
    }

    fn said(text: &str) -> End {
        End::Said(text.to_owned())
    }

    /// 게임 런처 is the way the app has always started the game: nothing about Nexon Plug is
    /// even looked into, and nothing is opened, though Nexon Plug is there.
    #[test]
    fn with_the_launcher_chosen_windows_is_asked_nothing() {
        let never = || -> NexonSoftware { panic!("Windows was asked") };
        for (by_itself, known) in [(false, false), (false, true), (true, false), (true, true)] {
            assert_eq!(first_try(StartWay::Launcher, by_itself, known, &never), First::AsEver);
            // With Nexon Plug chosen, Windows is asked nothing about a folder it is not for.
            assert_eq!(first_try(StartWay::NexonPlug, by_itself, false, &never), First::AsEver);
        }
    }

    /// With Nexon Plug chosen and there, its address starts the install Nexon's software
    /// knows, for the button and for the app by itself. Without it, whoever pressed the button
    /// is led to it: Nexon Game Manager installs it when given the address, and without the
    /// manager the page it is installed from opens. The app by itself goes by the launcher then.
    #[test]
    fn nexon_plug_starts_the_known_install_and_is_installed_where_it_is_missing() {
        let first =
            |by_itself: bool, nexon: NexonSoftware| first_try(StartWay::NexonPlug, by_itself, true, &move || nexon);
        let (plug, manager, none) = (NexonSoftware::Plug, NexonSoftware::ManagerOnly, NexonSoftware::NoManager);
        assert_eq!([first(false, plug), first(true, plug)], [First::Address, First::Address]);
        assert_eq!([first(false, manager), first(true, manager)], [First::AddressToInstall, First::AsEver]);
        assert_eq!([first(false, none), first(true, none)], [First::InstallPlug, First::AsEver]);
    }

    #[cfg(windows)]
    #[test]
    fn with_the_launcher_chosen_the_game_is_started_as_before_there_was_a_choice() {
        let scratch = Scratch::new("start-launcher");
        let dir = game_of(&mfp_kms::LIVE, &scratch, "game", true);
        let site = live(&scratch, Registered::at(&dir, 422).with_nexon_plug());
        for by_itself in [false, true] {
            let shell = Asked::new(false);
            let started = launch(&site, StartWay::Launcher, by_itself, true, &shell);
            assert_eq!((ended(started), shell.addresses()), (said(NOT_STARTED), Vec::new()));
        }

        // Without a launcher, the address stands in for it, and the game's page for that.
        std::fs::remove_file(dir.join("GameLauncher.exe")).unwrap();
        let start = |elevated: bool, shell: &Asked| ended(launch(&site, StartWay::Launcher, false, elevated, shell));
        let shell = Asked::new(false);
        assert_eq!((start(false, &shell), shell.addresses()), (End::HandedOn, vec![ADDRESS.to_owned()]));
        let failing = Asked::new(true);
        assert_eq!(start(false, &failing), said("게임 실행 페이지를 열 수 없습니다."));
        assert_eq!(failing.addresses(), [ADDRESS, GAME_PAGE]);
        // With administrator rights this way starts a launcher it has checked, and nothing
        // else: neither is opened.
        let raised = Asked::new(false);
        assert_eq!((start(true, &raised), raised.addresses()), (said(NOT_STARTED), Vec::new()));
    }

    /// The address starts the install Nexon's software knows. For any other folder it would
    /// start another game than the one on the screen, or none.
    #[cfg(windows)]
    #[test]
    fn nexon_plug_is_for_the_recorded_install_of_a_tried_client_only() {
        let scratch = Scratch::new("start-known");
        let (live_client, test_client) = (&mfp_kms::LIVE, &mfp_kms::TEST);
        let dir = game_of(live_client, &scratch, "game", true);
        let site = |client, name: &str, registry: Box<Registered>| {
            Site::of(client, scratch.0.join(name), StandIns::default(), registry.with_nexon_plug())
        };
        // A copy the user picked, beside the install that is registered.
        let copy = site(live_client, "data-of-the-copy", Registered::at(&dir, 422));
        let copied = game_of(live_client, &scratch, "copy", true);
        crate::records::choose_dir(&copy, copied.to_str()).unwrap();
        // An install that was only found where the installer usually puts it.
        let unrecorded = site(live_client, "data", Registered::at(&dir, 422).unrecorded());
        // The client this app was never tried on.
        let test_dir = game_of(test_client, &scratch, "test-game", true);
        let test = site(test_client, "data-of-the-test-world", Registered::at(&test_dir, 1208));
        for site in [&copy, &unrecorded, &test] {
            for by_itself in [false, true] {
                let shell = Asked::new(false);
                let started = launch(site, StartWay::NexonPlug, by_itself, true, &shell);
                assert_eq!((ended(started), shell.addresses()), (said(NOT_STARTED), Vec::new()));
            }
        }

        // A copy without a launcher is not started at all, as ever.
        std::fs::remove_file(copied.join("GameLauncher.exe")).unwrap();
        let shell = Asked::new(false);
        let started = launch(&copy, StartWay::NexonPlug, false, false, &shell);
        assert_eq!(ended(started), said("게임 런처를 찾을 수 없습니다."));
        assert_eq!(shell.addresses(), Vec::<String>::new());

        // What a build for trying the app out was told makes its made-up install a known one,
        // but not the test world's.
        let stood_in =
            |client| Site::of(client, scratch.0.join("data"), StandIns::of_a_session(), Registered::nowhere());
        assert!(known(&stood_in(live_client), &copied) && !known(&stood_in(test_client), &test_dir));
    }

    /// Where Nexon Game Manager is there and Nexon Plug is not, whoever pressed the button has
    /// the address opened all the same, once: the manager installs Nexon Plug and has it start
    /// the game, and the button rests while it does. With nobody there, the launcher starts it.
    #[cfg(windows)]
    #[test]
    fn with_nexon_game_manager_alone_the_button_has_it_install_nexon_plug() {
        let scratch = Scratch::new("start-manager-only");
        let dir = game_of(&mfp_kms::LIVE, &scratch, "game", true);
        let site = live(&scratch, Registered::at(&dir, 422).with_nexon_software(NexonSoftware::ManagerOnly));
        for elevated in [false, true] {
            let shell = Asked::new(false);
            assert_eq!(ended(launch(&site, StartWay::NexonPlug, false, elevated, &shell)), End::Installing);
            assert_eq!(*shell.opened.borrow(), [(ADDRESS.to_owned(), elevated)]);
        }
        // Where it cannot be handed on, the launcher starts the game as for Nexon Plug.
        let failing = Asked::new(true);
        let started = launch(&site, StartWay::NexonPlug, false, true, &failing);
        assert_eq!((ended(started), failing.addresses()), (said(NOT_STARTED), vec![ADDRESS.to_owned()]));
        let shell = Asked::new(false);
        let started = launch(&site, StartWay::NexonPlug, true, true, &shell);
        assert_eq!((ended(started), shell.addresses()), (said(NOT_STARTED), Vec::new()));
        // The button rests while the manager installs.
        assert!(INSTALLS >= Duration::from_secs(60));
    }

    /// Without Nexon Game Manager nothing answers the address. Whoever pressed the button is
    /// led to what is missing: the page Nexon Plug is installed from opens, and this app says
    /// nothing. Nothing counts as started then. Only where the page does not open either are
    /// they told. With nobody there, the launcher starts the game.
    #[cfg(windows)]
    #[test]
    fn without_nexon_game_manager_the_button_leads_to_nexon_plugs_page_and_the_app_by_itself_to_the_launcher() {
        let scratch = Scratch::new("start-without-plug");
        let dir = game_of(&mfp_kms::LIVE, &scratch, "game", true);
        let site = live(&scratch, Registered::at(&dir, 422));
        let told = "게임 이용을 위해 넥슨플러그가 필요합니다.\n설치하거나 게임 실행 방식을 변경해 주세요.";
        // Whether or not the app has administrator rights.
        for elevated in [false, true] {
            let shell = Asked::new(false);
            assert_eq!(ended(launch(&site, StartWay::NexonPlug, false, elevated, &shell)), End::Page);
            assert_eq!(*shell.opened.borrow(), [(PLUG_PAGE.to_owned(), elevated)]);

            let failing = Asked::new(true);
            assert_eq!(ended(launch(&site, StartWay::NexonPlug, false, elevated, &failing)), said(told));
            assert_eq!(*failing.opened.borrow(), tried(PLUG_PAGE, elevated));
        }
        let shell = Asked::new(false);
        let started = launch(&site, StartWay::NexonPlug, true, true, &shell);
        assert_eq!((ended(started), shell.addresses()), (said(NOT_STARTED), Vec::new()));
    }

    /// For the button and for the app by itself, with administrator rights and without: the
    /// address is opened once, by the desktop for an app that is raised.
    #[cfg(windows)]
    #[test]
    fn with_nexon_plug_the_clients_own_address_is_opened_once() {
        let scratch = Scratch::new("start-by-plug");
        for launcher in [true, false] {
            let dir = game_of(&mfp_kms::LIVE, &scratch, &format!("game-{launcher}"), launcher);
            let site = live(&scratch, Registered::at(&dir, 422).with_nexon_plug());
            for (by_itself, elevated) in [(false, false), (true, false), (false, true), (true, true)] {
                let shell = Asked::new(false);
                assert_eq!(ended(launch(&site, StartWay::NexonPlug, by_itself, elevated, &shell)), End::HandedOn);
                assert_eq!(*shell.opened.borrow(), [(ADDRESS.to_owned(), elevated)]);
            }
        }
    }

    /// Whatever is asked of an app with administrator rights, it never opens the address the
    /// game is started by: the desktop does, with the rights a double click there gives (see
    /// [`crate::shell`]). A web page it opens itself only after the desktop was asked and
    /// could not. With the launcher chosen nothing is opened at all.
    #[cfg(windows)]
    #[test]
    fn a_raised_app_never_opens_the_games_address_itself() {
        let scratch = Scratch::new("start-raised");
        let mut by_address = 0;
        let all = [NexonSoftware::Plug, NexonSoftware::ManagerOnly, NexonSoftware::NoManager];
        for case in 0..16 * all.len() {
            let is = |bit: u32| case & (1 << bit) != 0;
            let (fails, launcher, by_itself, chosen, nexon) = (is(0), is(1), is(2), is(3), all[case / 16]);
            let dir = game_of(&mfp_kms::LIVE, &scratch, &format!("game-{launcher}"), launcher);
            let site = live(&scratch, Registered::at(&dir, 422).with_nexon_software(nexon));
            let way = if chosen { StartWay::NexonPlug } else { StartWay::Launcher };
            let shell = Asked::new(fails);
            let _ = ended(launch(&site, way, by_itself, true, &shell));
            let opened = shell.opened.borrow();
            let itself: Vec<usize> = (0..opened.len()).filter(|at| !opened[*at].1).collect();
            // Only a page, and only right after the desktop was asked for that page and failed.
            for at in itself {
                let page = &opened[at].0;
                assert!(
                    page != ADDRESS && fails && at > 0 && opened[at - 1] == (page.clone(), true),
                    "case {case}: {opened:?}"
                );
            }
            assert!(opened.is_empty() || chosen, "case {case}: {opened:?}");
            let started = opened.iter().filter(|(address, _)| address == ADDRESS).count();
            let handed_on = match nexon {
                NexonSoftware::Plug => chosen,
                NexonSoftware::ManagerOnly => chosen && !by_itself,
                NexonSoftware::NoManager => false,
            };
            assert_eq!(started, usize::from(handed_on), "case {case}: {opened:?}");
            by_address += started;
        }
        assert_eq!(by_address, 12);
    }

    /// The launcher follows, where the folder has one, and otherwise the game's page.
    #[cfg(windows)]
    #[test]
    fn an_address_that_cannot_be_opened_is_not_opened_again() {
        let scratch = Scratch::new("start-fails");
        let dir = game_of(&mfp_kms::LIVE, &scratch, "game", true);
        let site = live(&scratch, Registered::at(&dir, 422).with_nexon_plug());
        for by_itself in [false, true] {
            let shell = Asked::new(true);
            let started = launch(&site, StartWay::NexonPlug, by_itself, true, &shell);
            assert_eq!(ended(started), said(NOT_STARTED));
            assert_eq!(shell.addresses(), [ADDRESS]);
        }
        std::fs::remove_file(dir.join("GameLauncher.exe")).unwrap();
        for elevated in [false, true] {
            let shell = Asked::new(true);
            let started = launch(&site, StartWay::NexonPlug, false, elevated, &shell);
            assert_eq!(ended(started), said("게임 실행 페이지를 열 수 없습니다."));
            let mut opened = vec![(ADDRESS.to_owned(), elevated)];
            opened.extend(tried(GAME_PAGE, elevated));
            assert_eq!(*shell.opened.borrow(), opened);
        }
    }

    /// The app's rights are for the launcher. Where Nexon Plug would start the game they are
    /// not asked for, and with the launcher chosen they are whenever the app is to start it.
    #[test]
    fn rights_are_needed_only_where_the_launcher_would_start_the_game() {
        let scratch = Scratch::new("start-rights");
        let dir = game_of(&mfp_kms::LIVE, &scratch, "game", true);
        let copied = game_of(&mfp_kms::LIVE, &scratch, "copy", true);
        let needed = |registry: Box<Registered>, picked: Option<&Path>, auto_start: bool, start_way: StartWay| {
            let site = live(&scratch, registry);
            crate::records::choose_dir(&site, picked.and_then(Path::to_str)).unwrap();
            let test = Site::of(&mfp_kms::TEST, scratch.0.join("test"), StandIns::default(), Registered::nowhere());
            let patcher = Patcher::of(scratch.0.join("app"), vec![site, test]);
            needs_rights(&patcher, &Settings { auto_start, start_way, ..Settings::default() })
        };
        let with_plug = || Registered::at(&dir, 422).with_nexon_plug();
        assert!(!needed(with_plug(), None, true, StartWay::NexonPlug));
        // Without Nexon Plug (also where Nexon Game Manager would install it for the button),
        // for a copy, for an install the registry does not name, and where no folder is found,
        // it would be the launcher.
        assert!(needed(Registered::at(&dir, 422), None, true, StartWay::NexonPlug));
        let manager_only = || Registered::at(&dir, 422).with_nexon_software(NexonSoftware::ManagerOnly);
        assert!(needed(manager_only(), None, true, StartWay::NexonPlug));
        assert!(needed(with_plug(), Some(&copied), true, StartWay::NexonPlug));
        assert!(needed(with_plug().unrecorded(), None, true, StartWay::NexonPlug));
        assert!(needed(Registered::nowhere().with_nexon_plug(), None, true, StartWay::NexonPlug));
        // The launcher was chosen.
        assert!(needed(with_plug(), None, true, StartWay::Launcher));
        // The app starts no game by itself.
        for way in [StartWay::NexonPlug, StartWay::Launcher] {
            assert!(!needed(with_plug(), None, false, way) && !needed(Registered::nowhere(), None, false, way));
        }
    }

    /// The user is asked about the rights as they set it so that the launcher starts the game
    /// by itself, and not where Nexon Plug does or where the app has them.
    #[test]
    fn the_rights_are_asked_about_as_the_launcher_comes_to_start_the_game_by_itself() {
        use crate::settings::asks_for_rights;
        let scratch = Scratch::new("start-asks");
        let dir = game_of(&mfp_kms::LIVE, &scratch, "game", true);
        let set = |auto_start: bool, start_way: StartWay| Settings { auto_start, start_way, ..Settings::default() };
        let (plug, launcher) = (StartWay::NexonPlug, StartWay::Launcher);
        let app = |registry: Box<Registered>| {
            let test = Site::of(&mfp_kms::TEST, scratch.0.join("test"), StandIns::default(), Registered::nowhere());
            Patcher::of(scratch.0.join("app"), vec![live(&scratch, registry), test])
        };

        let with_plug = app(Registered::at(&dir, 422).with_nexon_plug());
        let asked = |before: Settings, after: Settings| asks_for_rights(&with_plug, &before, &after, false);
        // Nexon Plug starts the game: nothing to ask.
        assert!(!asked(set(false, plug), set(true, plug)));
        assert!(!asked(set(true, launcher), set(true, plug)));
        // The launcher does from here on.
        assert!(asked(set(true, plug), set(true, launcher)));
        assert!(asked(set(false, launcher), set(true, launcher)));
        assert!(asked(set(false, plug), set(true, launcher)));
        // It does not, or did already.
        assert!(!asked(set(false, plug), set(false, launcher)) && !asked(set(true, launcher), set(false, launcher)));
        assert!(!asked(set(true, launcher), Settings { background: true, ..set(true, launcher) }));
        // An app that has the rights asks for none.
        assert!(!asks_for_rights(&with_plug, &set(true, plug), &set(true, launcher), true));

        // Without Nexon Plug the launcher starts the game by itself whichever is chosen.
        let without = app(Registered::at(&dir, 422));
        let asked = |before: Settings, after: Settings| asks_for_rights(&without, &before, &after, false);
        assert!(asked(set(false, plug), set(true, plug)));
        // It may have gone missing since the app was set so, with nobody asked: choosing the
        // launcher is asked about all the same, and going back from it is not.
        assert!(asked(set(true, plug), set(true, launcher)));
        assert!(!asked(set(true, launcher), set(true, plug)));
        // Nothing that was set has to do with starting the game.
        assert!(!asked(set(true, plug), Settings { background: true, ..set(true, plug) }));
    }
}
