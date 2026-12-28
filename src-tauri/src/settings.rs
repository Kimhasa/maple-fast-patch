//! What the user has set, and the file it is kept in.

use std::path::Path;

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::desk::tell_app;
use crate::game::needs_rights;
use crate::rights::elevated;
use crate::state::Patcher;
use crate::window::settle_tray;
use crate::wording::ASKS_TO_RESTART_WITH_RIGHTS;

/// What the user has set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Settings {
    /// Apply a patch as soon as one is found, without waiting for the button.
    pub(crate) auto_patch: bool,
    /// Say so when the game's maintenance has begun, has been extended or is over.
    pub(crate) maintenance_alert: bool,
    /// Which of the notifications about patches are shown; see [`PatchAlert`].
    pub(crate) patch_alert: PatchAlert,
    /// Which program the game is started by; see [`StartWay`].
    pub(crate) start_way: StartWay,
    /// Start the game by itself once a patch is done and the game can be played.
    pub(crate) auto_start: bool,
    /// Close this app when it has started the game.
    pub(crate) exit_after_start: bool,
    /// Closing the window only puts it away: the app stays at work, next to the clock.
    pub(crate) background: bool,
    /// The way of patching the user chose where a patch is started: with this, every run
    /// replaces game files as it builds them, whatever room the drive has; without it,
    /// every run builds them all first. The room a run needs is the room of that way.
    pub(crate) immediate: bool,
    /// What kind of drive the game is to be taken to be on. No switch sets this: it is a
    /// line in the settings file, for trying out by hand how a patch goes either way.
    #[serde(skip)]
    pub(crate) storage: DriveKind,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            auto_patch: false,
            maintenance_alert: true,
            patch_alert: PatchAlert::All,
            start_way: StartWay::DEFAULT,
            auto_start: false,
            exit_after_start: false,
            background: false,
            immediate: false,
            storage: DriveKind::Auto,
        }
    }
}

impl Settings {
    /// The switches as the settings file names them, one to a line: `auto-start on`.
    fn switches(&mut self) -> [(&'static str, &mut bool); 6] {
        [
            ("auto-patch", &mut self.auto_patch),
            ("maintenance-alert", &mut self.maintenance_alert),
            ("auto-start", &mut self.auto_start),
            ("exit-after-start", &mut self.exit_after_start),
            ("background", &mut self.background),
            ("immediate", &mut self.immediate),
        ]
    }

    /// What the settings file in `data`, the app's data folder, says. What it does not say
    /// stays as it is without one.
    pub(crate) fn load(data: &Path) -> Settings {
        let mut settings = Settings::default();
        let file = std::fs::read_to_string(data.join(FILE)).ok();
        for line in file.as_deref().unwrap_or_default().lines() {
            for (name, switch) in settings.switches() {
                match line.split_once(' ') {
                    Some((named, "on")) if named == name => *switch = true,
                    Some((named, "off")) if named == name => *switch = false,
                    _ => {}
                }
            }
            if let Some(alert) = line.strip_prefix("patch-alert ").and_then(PatchAlert::named) {
                settings.patch_alert = alert;
            }
            if let Some(way) = line.strip_prefix("start-way ").and_then(StartWay::named) {
                settings.start_way = way;
            }
            if let Some(kind) = line.strip_prefix("storage ").and_then(DriveKind::named) {
                settings.storage = kind;
            }
        }
        settings
    }

    fn save(mut self, data: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(data)?;
        let mut lines: Vec<String> = self
            .switches()
            .into_iter()
            .map(|(name, on)| format!("{name} {}", if *on { "on" } else { "off" }))
            .collect();
        // Written only where it is not all of them, which is what a file without the line
        // means: the file of a user who left it so is the one older releases wrote.
        if self.patch_alert != PatchAlert::All {
            lines.push(format!("patch-alert {}", self.patch_alert.word()));
        }
        // The same: only where it is not the way a file without the line means.
        if self.start_way != StartWay::DEFAULT {
            lines.push(format!("start-way {}", self.start_way.word()));
        }
        lines.push(format!("storage {}", self.storage.word()));
        std::fs::write(data.join(FILE), lines.join("\n"))
    }
}

/// What the settings file is called.
const FILE: &str = "settings";

/// Which notifications about patches are shown: that a patch has been registered on the
/// server, that a run is done, and that a run failed or was turned down once it had begun.
/// Those about the maintenance go by [`Settings::maintenance_alert`] alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PatchAlert {
    /// All of them: 모두.
    All,
    /// Only those that say a run failed: 실패만.
    Failures,
    /// None: 끔.
    Off,
}

impl PatchAlert {
    /// The choice a line of the settings file names: `patch-alert failures`. A word this
    /// app does not know names none.
    fn named(word: &str) -> Option<PatchAlert> {
        match word.trim() {
            "all" => Some(PatchAlert::All),
            "failures" => Some(PatchAlert::Failures),
            "off" => Some(PatchAlert::Off),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            PatchAlert::All => "all",
            PatchAlert::Failures => "failures",
            PatchAlert::Off => "off",
        }
    }

    /// Whether a notification about a patch is shown: one that says a run failed, or was
    /// turned down once it had begun (`failure`), or any other.
    pub(crate) fn shows(self, failure: bool) -> bool {
        match self {
            PatchAlert::All => true,
            PatchAlert::Failures => failure,
            PatchAlert::Off => false,
        }
    }
}

/// Which program the game is started by: 게임 실행 방식.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum StartWay {
    /// By Nexon Plug, with the address Nexon's own desktop shortcut opens: 넥슨플러그. For the
    /// install Nexon's software knows; any other is started by its launcher all the same.
    NexonPlug,
    /// By the launcher in the install folder: 게임 런처.
    Launcher,
}

impl StartWay {
    /// The way of a user who has chosen none, which is also what a settings file from before
    /// there was a choice means. To change it is to change it for everybody who left it so.
    pub(crate) const DEFAULT: StartWay = StartWay::NexonPlug;

    /// The way a line of the settings file names: `start-way launcher`. A word this app does
    /// not know names none.
    fn named(word: &str) -> Option<StartWay> {
        match word.trim() {
            "nexon-plug" => Some(StartWay::NexonPlug),
            "launcher" => Some(StartWay::Launcher),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            StartWay::NexonPlug => "nexon-plug",
            StartWay::Launcher => "launcher",
        }
    }
}

/// What kind of drive the engine is to take the game to be on: find out by itself, or be
/// told.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DriveKind {
    #[default]
    Auto,
    Fast,
    Slow,
}

impl DriveKind {
    /// The kind a line of the settings file names: `storage slow`.
    fn named(word: &str) -> Option<DriveKind> {
        match word.trim() {
            "auto" => Some(DriveKind::Auto),
            "fast" => Some(DriveKind::Fast),
            "slow" => Some(DriveKind::Slow),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            DriveKind::Auto => "auto",
            DriveKind::Fast => "fast",
            DriveKind::Slow => "slow",
        }
    }

    pub(crate) fn choice(self) -> mfp_engine::storage::Choice {
        use mfp_engine::storage::Choice;
        match self {
            DriveKind::Auto => Choice::Auto,
            DriveKind::Fast => Choice::Fast,
            DriveKind::Slow => Choice::Slow,
        }
    }
}

/// Takes in what the user has set on the page, and keeps it. Hands back a question for the
/// page to ask, where what was set calls for one: in an app that runs without administrator
/// rights, setting it so that the launcher starts the game by itself asks whether the app is to
/// start again with them. That comes of switching 패치 후 게임 자동 실행 on, and of choosing the
/// launcher with it on; see [`asks_for_rights`] and [`crate::rights`]. The setting is kept
/// whatever the answer, and a yes is given by
/// [`restart_with_rights`](crate::rights::restart_with_rights).
#[tauri::command]
pub(crate) fn set_settings(
    app: AppHandle,
    patcher: State<Patcher>,
    settings: Settings,
) -> Result<Option<&'static str>, String> {
    // The screen knows the switches only. What the settings file says beyond them stays.
    let storage = patcher.settings.lock().unwrap().storage;
    let settings = Settings { storage, ..settings };
    settings.save(&patcher.data).map_err(|_| NOT_KEPT.to_owned())?;
    let before = std::mem::replace(&mut *patcher.settings.lock().unwrap(), settings);
    let asks = asks_for_rights(&patcher, &before, &settings, elevated());
    if before.background != settings.background {
        settle_tray(&app);
    }
    // What a run asks of the drive goes by the way that is chosen: every folder is looked
    // at again at once, so that its line for the room says what holds now.
    if before.immediate != settings.immediate {
        patcher.sites.iter().for_each(|site| site.flow.lock().unwrap().look_soon());
    }
    // The page shows what is set, and the desks go by it: a patch that was waiting for the
    // user may be the app's to start from here on.
    tell_app(&app, &patcher);
    Ok(asks.then_some(ASKS_TO_RESTART_WITH_RIGHTS))
}

/// Whether the user is asked if the app is to start again with administrator rights, now
/// that they have set `settings` where `before` was set. `elevated` says whether it runs with
/// them already.
///
/// Whether the rights are needed goes by two of the settings and by this PC (see
/// [`needs_rights`]). Only a change of those two looks at the PC: this is called on the
/// window's thread, and the look reads the install folder.
///
/// This PC may have changed since `before` was set, with nobody asked: Nexon Plug was taken
/// off it, say, so that the launcher has become what starts the game. Choosing the launcher
/// is therefore asked about as something new, whatever `before` would come to by now.
pub(crate) fn asks_for_rights(patcher: &Patcher, before: &Settings, settings: &Settings, elevated: bool) -> bool {
    if (before.auto_start, before.start_way) == (settings.auto_start, settings.start_way) {
        return false;
    }
    let to_launcher = before.start_way != StartWay::Launcher && settings.start_way == StartWay::Launcher;
    let needed = !to_launcher && needs_rights(patcher, before);
    patcher.standing(elevated).asks(needed, needs_rights(patcher, settings))
}

/// What is said where what the user set cannot be kept.
const NOT_KEPT: &str = "설정을 저장할 수 없습니다.";

/// Chooses the immediate way, as choosing 즉시 패치 where the way of patching is chosen does,
/// and keeps the choice: in the settings file, and for the app from here on. A choice that
/// cannot be written down is not made, and what is said of that is handed back. Nobody is
/// told of it here; whoever chooses it tells the looks and the page, as [`set_settings`] does.
pub(crate) fn choose_immediate(patcher: &Patcher) -> Result<(), &'static str> {
    let chosen = Settings { immediate: true, ..*patcher.settings.lock().unwrap() };
    chosen.save(&patcher.data).map_err(|_| NOT_KEPT)?;
    *patcher.settings.lock().unwrap() = chosen;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    /// The settings file as the release before the sites wrote it, with nothing changed.
    const AS_INSTALLED: &str = "auto-patch off\nmaintenance-alert on\nauto-start off\nexit-after-start off\n\
                                background off\nimmediate off\nstorage auto";

    #[test]
    fn the_settings_file_is_written_as_before() {
        let scratch = Scratch::new("settings-written");
        // The app's data folder is made by whatever is first written to it.
        let data = scratch.0.join("data");
        Settings::default().save(&data).unwrap();
        assert_eq!(std::fs::read_to_string(data.join("settings")).unwrap(), AS_INSTALLED);
        assert_eq!(Settings::load(&data), Settings::default());
    }

    #[test]
    fn the_settings_file_is_read_as_before() {
        let scratch = Scratch::new("settings-read");
        let file = "auto-patch on\nmaintenance-alert off\nauto-start on\nexit-after-start on\nbackground on\n\
                    immediate on\nstorage slow";
        std::fs::write(scratch.0.join("settings"), file).unwrap();
        let read = Settings::load(&scratch.0);
        let all_on = Settings {
            auto_patch: true,
            maintenance_alert: false,
            patch_alert: PatchAlert::All,
            start_way: StartWay::NexonPlug,
            auto_start: true,
            exit_after_start: true,
            background: true,
            immediate: true,
            storage: DriveKind::Slow,
        };
        assert_eq!(read, all_on);
        // What was read is written back the same.
        read.save(&scratch.0).unwrap();
        assert_eq!(std::fs::read_to_string(scratch.0.join("settings")).unwrap(), file);
    }

    /// A file from an older release names fewer switches, and one edited by hand may hold
    /// anything. What is not said stays as it is without a file.
    #[test]
    fn what_the_settings_file_does_not_say_stays_as_it_is_without_one() {
        let scratch = Scratch::new("settings-partial");
        assert_eq!(Settings::load(&scratch.0), Settings::default());
        std::fs::write(scratch.0.join("settings"), "auto-start on\r\nbackground maybe\nno such switch\nstorage fast\n")
            .unwrap();
        let read = Settings::load(&scratch.0);
        assert_eq!(read, Settings { auto_start: true, storage: DriveKind::Fast, ..Settings::default() });
    }

    /// Anything but all of the notifications about patches is a line of its own, beside
    /// the lines older releases wrote, which stay as they were: such a release passes over a
    /// line it does not know. All of them again, and the file is the one they wrote.
    #[test]
    fn the_patch_alert_is_a_line_of_its_own_where_it_is_not_all_of_them() {
        let scratch = Scratch::new("settings-patch-alert");
        for (alert, line) in [(PatchAlert::Failures, "patch-alert failures"), (PatchAlert::Off, "patch-alert off")] {
            let settings = Settings { patch_alert: alert, ..Settings::default() };
            settings.save(&scratch.0).unwrap();
            let written = std::fs::read_to_string(scratch.0.join("settings")).unwrap();
            assert_eq!(written.lines().filter(|said| *said == line).count(), 1, "{written}");
            let known: Vec<&str> = written.lines().filter(|said| *said != line).collect();
            assert_eq!(known.join("\n"), AS_INSTALLED);
            assert_eq!(Settings::load(&scratch.0), settings);
        }
        Settings::default().save(&scratch.0).unwrap();
        assert_eq!(std::fs::read_to_string(scratch.0.join("settings")).unwrap(), AS_INSTALLED);
        assert_eq!(Settings::load(&scratch.0).patch_alert, PatchAlert::All);
    }

    /// A file that does not name the patch alert, or names it by a word this app does not
    /// know, means all of them.
    #[test]
    fn a_patch_alert_that_is_not_named_or_named_by_an_unknown_word_is_all_of_them() {
        let scratch = Scratch::new("settings-patch-alert-unknown");
        let files = [AS_INSTALLED, "patch-alert", "patch-alert  ", "patch-alert sometimes", "patch-alert FAILURES"];
        for file in files {
            std::fs::write(scratch.0.join("settings"), file).unwrap();
            assert_eq!(Settings::load(&scratch.0).patch_alert, PatchAlert::All, "{file:?}");
        }
        // A line written by hand, with a space after it and Windows' line ends, is read.
        std::fs::write(scratch.0.join("settings"), "patch-alert off \r\nbackground on\r\n").unwrap();
        let read = Settings::load(&scratch.0);
        assert_eq!(read, Settings { patch_alert: PatchAlert::Off, background: true, ..Settings::default() });
    }

    /// A way of starting the game that is not the usual one is a line of its own, beside the
    /// lines older releases wrote, which stay as they were. The usual one again, and the file
    /// is the one they wrote.
    #[test]
    fn the_start_way_is_a_line_of_its_own_where_it_is_not_the_default() {
        let scratch = Scratch::new("settings-start-way");
        let settings = Settings { start_way: StartWay::Launcher, ..Settings::default() };
        settings.save(&scratch.0).unwrap();
        let written = std::fs::read_to_string(scratch.0.join("settings")).unwrap();
        assert_eq!(written.lines().filter(|said| *said == "start-way launcher").count(), 1, "{written}");
        let known: Vec<&str> = written.lines().filter(|said| *said != "start-way launcher").collect();
        assert_eq!(known.join("\n"), AS_INSTALLED);
        assert_eq!(Settings::load(&scratch.0), settings);

        Settings::default().save(&scratch.0).unwrap();
        assert_eq!(std::fs::read_to_string(scratch.0.join("settings")).unwrap(), AS_INSTALLED);
        assert_eq!(Settings::load(&scratch.0).start_way, StartWay::NexonPlug);
    }

    /// A user who comes from a release without the choice has a file that does not name it,
    /// and gets Nexon Plug. So does one whose file names it by a word this app does not know.
    #[test]
    fn a_start_way_that_is_not_named_or_unknown_is_nexon_plug() {
        let scratch = Scratch::new("settings-start-way-unknown");
        let files = [AS_INSTALLED, "start-way", "start-way  ", "start-way browser", "start-way LAUNCHER"];
        for file in files {
            std::fs::write(scratch.0.join("settings"), file).unwrap();
            assert_eq!(Settings::load(&scratch.0).start_way, StartWay::NexonPlug, "{file:?}");
        }
        // Lines written by hand, with a space after them and Windows' line ends, are read.
        for (word, way) in [("launcher", StartWay::Launcher), ("nexon-plug", StartWay::NexonPlug)] {
            std::fs::write(scratch.0.join("settings"), format!("start-way {word} \r\nbackground on\r\n")).unwrap();
            let read = Settings::load(&scratch.0);
            assert_eq!(read, Settings { start_way: way, background: true, ..Settings::default() });
        }
    }

    /// The page is told the way of starting under its own name, a word for each, and gives it
    /// back the same way.
    #[test]
    fn the_page_has_the_start_way_under_its_own_names() {
        assert_eq!(serde_json::to_value(Settings::default()).unwrap()["startWay"], "nexonPlug");
        for (way, word) in [(StartWay::NexonPlug, "nexonPlug"), (StartWay::Launcher, "launcher")] {
            let settings = Settings { start_way: way, ..Settings::default() };
            let told = serde_json::to_value(settings).unwrap();
            assert_eq!(told["startWay"], word);
            assert_eq!(serde_json::from_value::<Settings>(told).unwrap(), settings, "{word}");
        }
    }

    /// Taking the immediate way where it is offered chooses it as the choice of the way does:
    /// it is written down, with all else as it was, and holds for the app from then on. Where
    /// it cannot be written down, nothing is chosen.
    #[test]
    fn taking_the_immediate_way_chooses_it_for_good_or_not_at_all() {
        let scratch = Scratch::new("settings-choose-immediate");
        let set = Settings {
            auto_patch: true,
            patch_alert: PatchAlert::Failures,
            storage: DriveKind::Slow,
            ..Settings::default()
        };
        set.save(&scratch.0).unwrap();
        let patcher = Patcher::of(scratch.0.clone(), Vec::new());
        assert_eq!(choose_immediate(&patcher), Ok(()));
        let chosen = Settings { immediate: true, ..set };
        assert_eq!((*patcher.settings.lock().unwrap(), Settings::load(&scratch.0)), (chosen, chosen));

        // The app's data folder is a file.
        let not_a_folder = scratch.0.join("not-a-folder");
        std::fs::write(&not_a_folder, "a file").unwrap();
        let patcher = Patcher::of(not_a_folder, Vec::new());
        assert_eq!(choose_immediate(&patcher), Err("설정을 저장할 수 없습니다."));
        assert_eq!(*patcher.settings.lock().unwrap(), Settings::default());
    }

    /// 모두 shows every notification about a patch, 실패만 those that say a run failed, and
    /// 끔 none.
    #[test]
    fn each_patch_alert_shows_the_notifications_it_is_named_for() {
        let shown = |alert: PatchAlert| (alert.shows(true), alert.shows(false));
        assert_eq!(shown(PatchAlert::All), (true, true));
        assert_eq!(shown(PatchAlert::Failures), (true, false));
        assert_eq!(shown(PatchAlert::Off), (false, false));
    }

    /// The page is told the patch alert under its own name, a word for each choice, and
    /// gives it back the same way.
    #[test]
    fn the_page_has_the_patch_alert_under_its_own_names() {
        let told = serde_json::to_value(Settings::default()).unwrap();
        assert_eq!(told["patchAlert"], "all");
        let words = [(PatchAlert::All, "all"), (PatchAlert::Failures, "failures"), (PatchAlert::Off, "off")];
        for (alert, word) in words {
            let mut given = told.clone();
            given["patchAlert"] = word.into();
            let given: Settings = serde_json::from_value(given).unwrap();
            assert_eq!(given, Settings { patch_alert: alert, ..Settings::default() }, "{word}");
        }
    }
}
