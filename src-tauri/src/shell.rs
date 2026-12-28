//! Having Windows open an address: the one Nexon's own software starts the game by, and the
//! web pages that belong to it.
//!
//! An address is answered by whatever program is set down for it on this PC, which any
//! program of the user's can change and nothing here can check. Opened by this app, that
//! program runs with the rights this app runs with. So an app that runs with administrator
//! rights asks the desktop to open it, the shell the user's own double clicks go to: what
//! answers then has the rights a double click on Nexon's shortcut gives it, and none of this
//! app's. On a PC where every program runs with administrator rights (one with Windows'
//! prompt switched off, as the seats of a PC room are) the desktop has them too, and so has
//! every program that could have changed what answers: nothing is handed on that was not
//! there.
//!
//! The address the game is started by is never opened by such an app itself. Where the
//! desktop cannot be asked it stays closed, and the game is started another way. A web page
//! is not what starts the game, and one that stays closed leaves the user with nothing: there
//! the app opens it itself, as it opened every page before the desktop could be asked; see
//! [`page_opened`].
//!
//! No debug build opens anything here: it writes down what it would have opened; see
//! [`Noted`]. Which of the two an app has is decided in one place, [`of`], and the one that
//! really opens cannot be made anywhere else.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

use crate::log::log_line;
use crate::rights::elevated;

/// What opens an address for the app. The app asks Windows, and a test answers in its place.
pub(crate) trait Shell {
    /// Opens `address`. With `by_desktop` it is the desktop shell that opens it, with the
    /// rights that one has, and this app opens nothing: so an app that runs with
    /// administrator rights asks, of whatever it has opened.
    ///
    /// The error is a line for the log, and names nothing of this PC.
    fn open(&self, address: &str, by_desktop: bool) -> Result<(), String>;
}

/// What opens addresses for this build of the app: Windows for a release build, and nothing
/// for a debug build, whatever it was started with.
pub(crate) fn of(app: &AppHandle) -> Box<dyn Shell> {
    if cfg!(debug_assertions) { Box::new(Noted) } else { Box::new(Desktop(app.clone())) }
}

/// Opens a web page the user asked to see.
pub(crate) fn open_page(app: &AppHandle, page: &str) -> Result<(), String> {
    page_opened(of(app).as_ref(), page, elevated())
}

/// Has `shell` open the web page `page`. `elevated` says whether this app runs with
/// administrator rights: then the desktop is asked to open it, and where it cannot be asked,
/// the app opens the page itself after all. That is how it opened every page before there
/// was a desktop to ask. Not so the address the game is started by: see the top of this file.
pub(crate) fn page_opened(shell: &dyn Shell, page: &str, elevated: bool) -> Result<(), String> {
    shell.open(page, elevated).or_else(|why| if elevated { shell.open(page, false) } else { Err(why) })
}

/// The desktop of this PC. Made by [`of`] alone.
struct Desktop(AppHandle);

impl Shell for Desktop {
    fn open(&self, address: &str, by_desktop: bool) -> Result<(), String> {
        if by_desktop {
            // Never by the opener below, whatever comes of this: it would hand the rights on.
            return open_by_shell(address);
        }
        self.0.opener().open_url(address, None::<&str>).map_err(|_| "Windows did not open it".to_owned())
    }
}

/// Stands in for the desktop in a debug build: what would be opened is written to the log,
/// and nothing is. So a build for trying the app out starts nothing of Nexon's by address,
/// and opens no page.
struct Noted;

impl Shell for Noted {
    fn open(&self, address: &str, _: bool) -> Result<(), String> {
        log_line(&format!("would open {address}"));
        Ok(())
    }
}

/// What of Nexon's software that starts a game by its address is on this PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NexonSoftware {
    /// Nexon Game Manager, which answers the address, and Nexon Plug, which it hands the
    /// start to.
    Plug,
    /// Nexon Game Manager without Nexon Plug. Given the address, it fetches Nexon Plug's
    /// installer from Nexon and runs it with administrator rights, which Windows asks the user
    /// for, and tells it to start the game once it is there. That is what Nexon Game Manager's
    /// own program file says it does (read, and not tried).
    ManagerOnly,
    /// No Nexon Game Manager: nothing answers the address.
    NoManager,
}

/// What of Nexon's software is on this PC; see [`NexonSoftware`]. Nexon Game Manager is what
/// answers the address the game is started by, and Nexon Plug what it hands the start to.
pub(crate) fn nexon_software() -> NexonSoftware {
    if !answers("ngm") {
        NexonSoftware::NoManager
    } else if answers("nexonplug") {
        NexonSoftware::Plug
    } else {
        NexonSoftware::ManagerOnly
    }
}

/// Whether a program is set down for addresses that begin with `scheme`, and is there.
/// Windows itself says which program that would be, by the same rules it opens one by.
/// Nothing is opened.
fn answers(scheme: &str) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;

        use windows_sys::Win32::Foundation::S_OK;
        use windows_sys::Win32::UI::Shell::{
            ASSOCF_INIT_IGNOREUNKNOWN, ASSOCF_IS_PROTOCOL, ASSOCF_NOTRUNCATE, ASSOCSTR_EXECUTABLE, AssocQueryStringW,
        };

        use crate::wide::to_wide;
        // Without the last of the three, Windows names the program that asks the user what to
        // open an unknown thing with.
        let how = ASSOCF_IS_PROTOCOL | ASSOCF_NOTRUNCATE | ASSOCF_INIT_IGNOREUNKNOWN;
        let (scheme, verb) = (to_wide(scheme), to_wide("open"));
        let mut program = [0u16; 1024];
        let mut length = program.len() as u32;
        // SAFETY: the texts are NUL-terminated and outlive the call, and it writes no more
        // units than it is told the buffer has.
        let answer = unsafe {
            AssocQueryStringW(
                how,
                ASSOCSTR_EXECUTABLE,
                scheme.as_ptr(),
                verb.as_ptr(),
                program.as_mut_ptr(),
                &mut length,
            )
        };
        let end = program.iter().position(|unit| *unit == 0).unwrap_or(0);
        let program = std::ffi::OsString::from_wide(&program[..end]);
        answer == S_OK && !program.is_empty() && std::path::Path::new(&program).is_file()
    }
    #[cfg(not(windows))]
    {
        let _ = scheme;
        false
    }
}

/// How long the desktop shell is given to take a request. It answers at once, unless it
/// hangs.
const TAKES_AT_MOST: Duration = Duration::from_secs(5);

/// Has the desktop shell open `address`, as a double click on a shortcut to it would.
fn open_by_shell(address: &str) -> Result<(), String> {
    /// How a program is asked to show itself where nobody asks for anything special.
    const AS_USUAL: i32 = 1;
    have_shell_open(address, None, AS_USUAL)
}

/// Has the desktop shell open `file`, a program or an address, with `arguments` where there
/// are any, and shown as `show` says (the numbers `ShowWindow` goes by).
///
/// That it went well says that the shell took the request, and no more: what becomes of it
/// then, nobody is told.
fn have_shell_open(file: &str, arguments: Option<&str>, show: i32) -> Result<(), String> {
    let (file, arguments) = (file.to_owned(), arguments.map(str::to_owned));
    in_time(TAKES_AT_MOST, move |request| on_this_thread(&file, arguments.as_deref(), show, request))
}

/// A request to the desktop shell, as whoever makes it and whoever waits for it share it.
/// One of two things comes of it, and never both: it is made, or it is given up.
#[derive(Default)]
struct Request(AtomicU8);

impl Request {
    const WAITING: u8 = 0;
    const ASKING: u8 = 1;
    const GIVEN_UP: u8 = 2;

    /// Said right before the shell is asked. Whether it still may be: not once whoever waits
    /// has given up, and gone on to start the game another way.
    fn asks(&self) -> bool {
        self.goes_to(Request::ASKING)
    }

    /// Said by whoever waits when the time is up. Whether nothing will be opened any more:
    /// not where the shell is being asked already.
    fn gives_up(&self) -> bool {
        self.goes_to(Request::GIVEN_UP)
    }

    fn goes_to(&self, state: u8) -> bool {
        self.0.compare_exchange(Request::WAITING, state, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }
}

/// Has `ask` make a request on a thread of its own and waits for it, `at_most` so long.
/// `ask` says [`Request::asks`] right before it does what cannot be taken back.
///
/// A shell that hangs is not waited for. The thread may then still be at it: a request that
/// was not made by that time never is, and one that is being made counts as made, so that
/// the game is not started a second time another way.
fn in_time(at_most: Duration, ask: impl FnOnce(&Request) -> Result<(), String> + Send + 'static) -> Result<(), String> {
    let request = Arc::new(Request::default());
    let (says, said) = mpsc::channel();
    let shared = Arc::clone(&request);
    std::thread::spawn(move || {
        // Nobody listens any more where the time was up.
        let _ = says.send(ask(&shared));
    });
    match said.recv_timeout(at_most) {
        Ok(done) => done,
        Err(_) if request.gives_up() => Err("the desktop shell did not answer in time".to_owned()),
        Err(_) => Ok(()),
    }
}

/// Asks the desktop shell on the thread this is called on, which is one that does nothing
/// else: what Windows needs to know of a thread before it can ask another program is said
/// here, and taken back.
fn on_this_thread(file: &str, arguments: Option<&str>, show: i32, request: &Request) -> Result<(), String> {
    #[cfg(windows)]
    {
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
        };
        // SAFETY: the thread is a fresh one, and nothing on it has been set up another way.
        let ready = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        let failed = |code: i32| format!("the desktop shell could not be asked ({:#010x})", code as u32);
        if ready.is_err() {
            return Err(failed(ready.0));
        }
        // Only the number of an error is kept: the error itself may hold on to something that
        // has to be let go before the thread is done with all this.
        let done = ask_shell(file, arguments, show, request).map_err(|err| err.code().0);
        // SAFETY: it takes back the call above, once, and nothing that call was needed for is
        // left: whatever was asked for was let go inside `ask_shell`.
        unsafe { CoUninitialize() };
        done.map_err(failed)
    }
    #[cfg(not(windows))]
    {
        let _ = (file, arguments, show, request);
        Err("there is no desktop shell".to_owned())
    }
}

/// Asks the desktop shell to open `file`: the way there is the one Microsoft describes for a
/// program with administrator rights that is to start another without them. The shell keeps
/// a list of its windows, the desktop is one of them, and behind the desktop is an object
/// that opens things in the shell's own process.
///
/// Every step may fail, and none is made up for. Without a desktop the second one does, with
/// an error whose number is 0.
#[cfg(windows)]
fn ask_shell(file: &str, arguments: Option<&str>, show: i32, request: &Request) -> windows::core::Result<()> {
    use windows::Win32::Foundation::E_ABORT;
    use windows::Win32::System::Com::{
        CLSCTX_LOCAL_SERVER, CoAllowSetForegroundWindow, CoCreateInstance, IDispatch, IServiceProvider,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::{
        IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows, SID_STopLevelBrowser, SVGIO_BACKGROUND,
        SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellWindows,
    };
    use windows::core::{BSTR, Interface};

    let nothing = VARIANT::default();
    let mut window = 0;
    // SAFETY: the thread is set up for calls of this kind (see `on_this_thread`). What is
    // handed in outlives each call, and everything handed out is let go when this function
    // is done, which is before the thread is not set up any more.
    let shell: IShellDispatch2 = unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let desktop = windows.FindWindowSW(&nothing, &nothing, SWC_DESKTOP, &mut window, SWFO_NEEDDISPATCH)?;
        let browser: IShellBrowser = desktop.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
        let background: IDispatch = browser.QueryActiveShellView()?.GetItemObject(SVGIO_BACKGROUND)?;
        background.cast::<IShellFolderViewDual>()?.Application()?.cast()?
    };
    if !request.asks() {
        return Err(E_ABORT.into());
    }
    let arguments = arguments.map_or_else(VARIANT::default, VARIANT::from);
    // SAFETY: as above.
    unsafe {
        // What the shell opens may come to the front, as this app could. Without that it
        // opens all the same.
        let _ = CoAllowSetForegroundWindow(&shell, None);
        shell.ShellExecute(&BSTR::from(file), &arguments, &nothing, &VARIANT::from("open"), &VARIANT::from(show))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows is asked what it would open, and nothing is opened.
    #[test]
    fn a_scheme_nobody_answers_is_not_answered() {
        for scheme in ["mfp-nobody-answers-this", "mfp nobody answers this", ""] {
            assert!(!answers(scheme), "{scheme:?}");
        }
    }

    /// Whoever waited has gone on to start the game another way: the thread that comes round
    /// to asking after that asks nothing.
    #[test]
    fn a_request_that_was_given_up_is_never_made() {
        let request = Request::default();
        assert!(request.gives_up());
        assert!(!request.asks());

        // The same with the thread: it hangs until the time is up, and then goes on.
        let (goes_on, waits) = mpsc::channel();
        let (says, said) = mpsc::channel();
        let answer = in_time(Duration::from_millis(20), move |request| {
            waits.recv().unwrap();
            says.send(request.asks()).unwrap();
            Ok(())
        });
        assert_eq!(answer, Err("the desktop shell did not answer in time".to_owned()));
        goes_on.send(()).unwrap();
        assert_eq!(said.recv(), Ok(false));
    }

    /// The other way round: a shell that was asked and does not come back may well have
    /// opened it. That counts as opened, and nothing is started a second time.
    #[test]
    fn a_request_that_is_being_made_is_not_given_up() {
        let request = Request::default();
        assert!(request.asks());
        assert!(!request.gives_up());
        // It is made once.
        assert!(!request.asks());

        // A second is far more than the thread needs to come round to asking.
        let (goes_on, waits) = mpsc::channel::<()>();
        let answer = in_time(Duration::from_secs(1), move |request| {
            assert!(request.asks());
            let _ = waits.recv();
            Err("it came to nothing in the end".to_owned())
        });
        assert_eq!(answer, Ok(()));
        drop(goes_on);
    }

    /// What the shell says in time is what is handed on.
    #[test]
    fn a_request_that_is_answered_in_time_ends_as_the_shell_says() {
        let long = Duration::from_secs(60);
        assert_eq!(in_time(long, |request| if request.asks() { Ok(()) } else { Err(String::new()) }), Ok(()));
        assert_eq!(in_time(long, |_| Err("no desktop".to_owned())), Err("no desktop".to_owned()));
    }

    /// The desktop of a made-up PC: it cannot be asked where `absent`, and takes down who
    /// was to open what: itself (`true`) or the app.
    struct Asked {
        absent: bool,
        opened: std::cell::RefCell<Vec<bool>>,
    }

    impl Shell for Asked {
        fn open(&self, _: &str, by_desktop: bool) -> Result<(), String> {
            self.opened.borrow_mut().push(by_desktop);
            if by_desktop && self.absent { Err("no desktop".to_owned()) } else { Ok(()) }
        }
    }

    /// An app with administrator rights has the desktop open a web page, and opens it itself
    /// only where there is no desktop to ask. Without the rights the app opens it, once.
    #[test]
    fn a_raised_app_opens_a_page_itself_only_where_the_desktop_cannot_be_asked() {
        let opened = |absent: bool, elevated: bool| {
            let shell = Asked { absent, opened: std::cell::RefCell::default() };
            let answer = page_opened(&shell, "https://example.invalid/", elevated);
            (answer, shell.opened.into_inner())
        };
        assert_eq!(opened(false, true), (Ok(()), vec![true]));
        assert_eq!(opened(true, true), (Ok(()), vec![true, false]));
        for absent in [false, true] {
            assert_eq!(opened(absent, false), (Ok(()), vec![false]));
        }
    }

    /// The whole way to the desktop shell and back, on a real desktop. What it is asked to
    /// open is Windows' own command line, hidden, which writes one small file and is gone.
    /// Nothing else is ever opened through the shell by a test.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs a desktop, and has it start a hidden command line: run by hand"]
    fn the_desktop_shell_opens_what_it_is_asked_to() {
        use std::time::Instant;

        use crate::scratch::Scratch;
        const HIDDEN: i32 = 0;
        let scratch = Scratch::new("desktop-shell");
        let marker = scratch.0.join("marker.txt");
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
        let command_line = std::env::var("ComSpec").unwrap_or_else(|_| format!(r"{system}\System32\cmd.exe"));
        let arguments = format!(r#"/c echo asked>"{}""#, marker.display());

        assert_eq!(have_shell_open(&command_line, Some(&arguments), HIDDEN), Ok(()));
        let written = || std::fs::read_to_string(&marker).is_ok_and(|said| said.trim() == "asked");
        let asked = Instant::now();
        while !written() && asked.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(written(), "the shell took the request, and nothing came of it");
        // The command line may have the file open for a moment longer.
        let done = Instant::now();
        while std::fs::remove_dir_all(&scratch.0).is_err() && done.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!scratch.0.exists());
    }
}
