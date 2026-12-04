//! Tests of what a run that failed is said as: the text and how it is laid out, what it says
//! the run left of the install folder, and the files it names, which it names from the install
//! folder on and nowhere else.

use std::io;
use std::path::PathBuf;

use super::*;
use crate::harness::StandIns;
use crate::made::Registered;
use crate::wording::describe_run_error;

/// The live game's install folder on the made-up PC the failures here are of.
const INSTALL: &str = r"C:\Nexon\Maple";
/// What the live game is called, for the sentences that name it.
const GAME: &str = "메이플스토리";
/// A moment of the tests' own: 02:24 on the 27th of November 2026, in Korea.
const AT: u64 = 1_795_713_840;

fn install() -> PathBuf {
    PathBuf::from(INSTALL)
}

/// A run of the patch to 1.2.422 that failed at building the new files, the safe way: one new
/// file was not what the patch said it would be, and nothing of the folder was changed.
fn new_file_mismatch() -> Failed {
    Failed {
        server: Server::Live,
        step: Some(Stage::Rebuild),
        cause: "새 게임 파일 검사에 실패했습니다.".to_owned(),
        from: Some("Ver 1.2.421".to_owned()),
        to: Some("Ver 1.2.422".to_owned()),
        immediate: false,
        folder: Folder::Unchanged,
        files: vec!["Map001.wz".to_owned()],
    }
}

/// What the engine said of a run, taken in as the run takes it in.
fn traced(events: &[Event]) -> Traces {
    let mut traces = Traces::default();
    for event in events {
        traces.heard(event);
    }
    traces
}

/// What the system would not do, as the engine says it: the step and the file it was to be
/// done to. The system's own words follow.
fn not_done(what: &str) -> Error {
    Error::Io { what: what.to_owned(), source: io::Error::other("Access is denied. (os error 5)") }
}

/// How many columns stand before what is said of each row of `text`: of every line that has a
/// name and something said of it.
fn value_columns(text: &str) -> Vec<usize> {
    let column = |line: &str| {
        let gap = line.find("  ")?;
        Some(width(&line[..gap]) + line[gap..].find(|c| c != ' ')?)
    };
    text.lines().filter_map(column).collect()
}

#[test]
fn a_run_that_failed_is_said_in_rows_whose_values_begin_where_the_report_of_the_check_has_them() {
    let said = text("0.1.0", AT, &new_file_mismatch());
    let expected = "\
Maple Fast Patch 0.1.0 · 2026.11.27 02:24

[패치 오류]
서버              본섭
단계              새 게임 파일 생성
원인              새 게임 파일 검사에 실패했습니다.
현재 버전         Ver 1.2.421
대상 버전         Ver 1.2.422
패치 방식         일반 패치
폴더 상태         변경 없음

[관련 파일]
Map001.wz";
    assert_eq!(said, expected);
    // A letter of Korean takes two columns, and what is said begins at the eighteenth.
    assert_eq!(value_columns(&said), [VALUES_AT; 7]);
}

/// The step is the one the screen showed, in the words it showed it by, which are the ones the
/// measurement of a finished run names its steps by.
#[test]
fn the_step_a_run_failed_at_is_named_as_the_screen_named_it() {
    let named = [
        (Stage::Download, "패치 파일 다운로드"),
        (Stage::VerifyPatch, "패치 파일 검사"),
        (Stage::VerifyInstall, "게임 파일 검사"),
        (Stage::Trial, "패치 사전 확인"),
        (Stage::Rebuild, "새 게임 파일 생성"),
        (Stage::Apply, "게임 파일 반영"),
    ];
    for (step, name) in named {
        let said = text("0.1.0", AT, &Failed { step: Some(step), ..new_file_mismatch() });
        assert!(said.contains(&format!("\n{}\n", row("단계", name))), "{step:?}: {said}");
    }
}

/// The test world's run, turned down before it had come to its first step: the game was
/// started in the moment after it was begun. The folder was found partly new by a run before
/// it, and nothing proves which version it is at, so neither version is known. The screen named
/// no step, the failure names no file, and the text says nothing of either.
#[test]
fn what_is_not_known_is_said_to_be_so_and_a_group_with_nothing_in_it_is_left_out() {
    let turned_down = Failed {
        server: Server::Test,
        step: None,
        cause: "메이플스토리 테스트월드를 종료한 후 실행해 주세요.".to_owned(),
        from: None,
        to: None,
        immediate: true,
        folder: Folder::PartlyNew,
        files: Vec::new(),
    };
    let expected = "\
Maple Fast Patch 0.2.0 · 2026.11.27 02:24

[패치 오류]
서버              테섭
원인              메이플스토리 테스트월드를 종료한 후 실행해 주세요.
현재 버전         확인 불가
대상 버전         확인 불가
패치 방식         즉시 패치
폴더 상태         일부 반영";
    assert_eq!(text("0.2.0", AT, &turned_down), expected);
}

/// The file names a failure has are all listed, one to a line, up to five hundred. Those
/// beyond are counted in one line after them.
#[test]
fn more_than_five_hundred_files_are_listed_up_to_five_hundred_and_the_rest_counted() {
    let listed = |count: usize| {
        let files = (1..=count).map(|n| format!(r"Data\Map\Map{n:04}.wz")).collect();
        let said = text("0.1.0", AT, &Failed { files, ..new_file_mismatch() });
        let (_, files) = said.split_once("\n[관련 파일]\n").unwrap();
        files.lines().map(str::to_owned).collect::<Vec<String>>()
    };
    let many = listed(520);
    assert_eq!(many.len(), 501);
    assert_eq!((many[0].as_str(), many[499].as_str()), (r"Data\Map\Map0001.wz", r"Data\Map\Map0500.wz"));
    assert_eq!(many[500], "외 20개");
    let all = listed(500);
    assert_eq!((all.len(), all[499].as_str()), (500, r"Data\Map\Map0500.wz"));
}

/// What the run left of the install folder is the engine's word: what the run went through,
/// and what the engine says of the folder once it has ended. Where that does not tell, it is
/// said not to be known.
#[test]
fn the_folder_is_said_to_be_as_the_engine_says_the_run_left_it() {
    use Stage::{Apply, Download, Rebuild, VerifyInstall, VerifyPatch};
    let placed = || Event::Placed { name: r"Data\Base.wz".to_owned() };
    let file = || Event::File(r"Data\Base.wz".to_owned());
    let to_build = [Event::Stage(Download), Event::Stage(VerifyPatch), Event::Stage(VerifyInstall)];
    let built = [&to_build[..], &[Event::Stage(Rebuild), file()]].concat();
    let applying = [&built[..], &[Event::Stage(Apply), file()]].concat();
    let restored = |how| [&[Event::Restored(how)][..], &to_build[..]].concat();
    let left = |events: &[Event], began: bool, half_patched: bool, cut_off: bool| {
        folder_left(&traced(events), began, half_patched, cut_off)
    };

    // Failed before anything was asked of the engine, at the server: nothing was changed.
    assert_eq!(left(&[], false, false, false), Folder::Unchanged);
    // The safe way changes nothing before its apply.
    assert_eq!(left(&built, false, false, false), Folder::Unchanged);
    // Its apply failed, and was undone; or it could not be undone, and is still to be.
    assert_eq!(left(&applying, false, false, false), Folder::PutBack);
    assert_eq!(left(&applying, false, false, true), Folder::NotPutBack);
    // An apply that was cut off before the run was put back as the run began.
    assert_eq!(left(&restored(Leftover::RolledBack), false, false, false), Folder::PutBack);
    assert_eq!(left(&restored(Leftover::Restored), false, false, false), Folder::PutBack);
    // Put back without its record, and not found to be the version before the patch.
    assert_eq!(left(&restored(Leftover::PutBack), false, false, false), Folder::Unknown);
    // An apply is still to be undone that this run never began: not of its doing.
    assert_eq!(left(&to_build, false, false, true), Folder::Unknown);

    // The immediate way put files in place for good, and the folder is marked as partly new.
    let early = [&to_build[..], &[Event::Stage(Rebuild), file(), placed()]].concat();
    assert_eq!(left(&early, false, true, false), Folder::PartlyNew);
    // So it is where a run before this one left it so, and this one put nothing in.
    assert_eq!(left(&to_build, true, true, false), Folder::PartlyNew);
    // The mark went down and the first file would not go in: nothing of the folder changed.
    let pinned_only = [&to_build[..], &[Event::Stage(Rebuild), file(), file()]].concat();
    assert_eq!(left(&pinned_only, false, true, false), Folder::Unchanged);
    // Nor did it where the run first put back an apply cut off before it: that is what it did.
    let restored_then_pinned = [&restored(Leftover::RolledBack)[..], &[Event::Stage(Rebuild), file()]].concat();
    assert_eq!(left(&restored_then_pinned, false, true, false), Folder::PutBack);
    // Its apply at the end failed, and was undone: the files placed ahead of it stay.
    let then_applying = [&early[..], &[Event::Stage(Apply), file()]].concat();
    assert_eq!(left(&then_applying, false, true, false), Folder::PartlyNew);
    // Or could not be undone.
    assert_eq!(left(&then_applying, false, true, true), Folder::NotPutBack);
    // Files went in for good, and nothing says the folder is partly new.
    assert_eq!(left(&early, false, false, false), Folder::Unknown);
}

#[test]
fn the_folder_is_said_in_the_words_given_for_it() {
    let words = [
        (Folder::Unchanged, "변경 없음"),
        (Folder::PutBack, "복구 완료"),
        (Folder::NotPutBack, "복구 실패"),
        (Folder::PartlyNew, "일부 반영"),
        (Folder::Unknown, "확인 불가"),
    ];
    for (folder, word) in words {
        let said = text("0.1.0", AT, &Failed { folder, ..new_file_mismatch() });
        assert!(said.contains(&format!("\n{}\n", row("폴더 상태", word))), "{folder:?}: {said}");
    }
}

/// The files a failure names, each from the install folder on: as the patch names them, and
/// as a path the system was given. A path that leads anywhere else is no file of the game.
#[test]
fn the_files_a_failure_names_are_listed_from_the_install_folder_on_and_none_elsewhere() {
    let named = |err: &Error| files_named(err, &install());
    // The patch names them from the install folder on, as they are listed.
    let mismatch = Error::OriginalMismatch(vec![
        r"Data\Base\Base.wz".to_owned(),
        r"Data\Map\Map001.wz".to_owned(),
        "MapleStory.exe".to_owned(),
    ]);
    assert_eq!(named(&mismatch), [r"Data\Base\Base.wz", r"Data\Map\Map001.wz", "MapleStory.exe"]);
    assert_eq!(named(&Error::NewFileMismatch("Map001.wz".to_owned())), ["Map001.wz"]);

    // What the system would not do names the file after the step, with its whole path. Of the
    // system's own words, nothing is listed.
    assert_eq!(named(&not_done(r"place C:\Nexon\Maple\Data\Map\Map001.wz")), [r"Data\Map\Map001.wz"]);
    assert_eq!(
        named(&not_done(r"find the built file C:\Nexon\Maple\.maple-fast-patch\new\Data\Base.wz")),
        [r".maple-fast-patch\new\Data\Base.wz"]
    );
    // However the folder is written: with the mark Windows puts in front of the path a folder
    // really has, in capitals or small letters, with forward slashes.
    assert_eq!(named(&not_done(r"rename \\?\C:\NEXON\maple\Data\Base.wz")), [r"Data\Base.wz"]);
    assert_eq!(named(&not_done("open C:/Nexon/Maple/Data/Base.wz")), ["Data/Base.wz"]);
    // A file anywhere else: in the app's own folder, under the user's, on another computer,
    // or in a folder whose name only begins like the install folder's.
    for elsewhere in [
        r"write C:\Users\kim\AppData\Local\com.maplefastpatch.app\patches\00421to00422.patch.part",
        r"open \\DESKTOP-KIM\patches\00421to00422.patch",
        r"open C:\Nexon\Maple2\Data\Base.wz",
        r"open C:\Nexon\Maple",
        "write the apply journal",
    ] {
        assert!(named(&not_done(elsewhere)).is_empty(), "{elsewhere}");
    }

    // What a check that has to pass before the folder is changed names: files another
    // program holds, a folder that leads elsewhere, and what a game folder is missing. Of the
    // game's programs that are open, nothing is listed: they are no files the patch is about.
    let blocked = Error::Blocked(vec![
        Problem::GameRunning { names: vec!["MapleStory.exe".to_owned()] },
        Problem::FilesLocked {
            files: vec![install().join(r"Data\Base\Base.wz"), PathBuf::from(r"E:\kim\Maple\Data\Base.wz")],
        },
        Problem::OutsideInstall { dir: install().join(r"Data\Sound") },
        Problem::NotAnInstallDir { dir: install(), missing: "MapleStory.exe" },
        Problem::NotWritable { dir: install(), reason: "denied".to_owned() },
    ]);
    assert_eq!(named(&blocked), [r"Data\Base\Base.wz", r"Data\Sound", "MapleStory.exe"]);

    // A name the patch gives that leads out of the install folder is listed as it is given,
    // where it is given from the folder on; one that begins at a drive or a separator is not.
    assert_eq!(named(&Error::UnsafePath(r"..\..\Windows\evil.dll".to_owned())), [r"..\..\Windows\evil.dll"]);
    for rooted in [r"C:\Windows\evil.dll", r"\Windows\evil.dll", r"\\host\share\evil.dll", "C:evil.dll"] {
        assert!(named(&Error::UnsafePath(rooted.to_owned())).is_empty(), "{rooted}");
    }

    // A file named twice is listed once.
    let twice = Error::OriginalMismatch(vec!["Base.wz".to_owned(), "Map.wz".to_owned(), "Base.wz".to_owned()]);
    assert_eq!(named(&twice), ["Base.wz", "Map.wz"]);
    // Most failures name no file.
    let none = [
        Error::Download { status: Some(503), detail: "unexpected answer".to_owned() },
        Error::NotPublished,
        Error::NotAPatchFile,
        Error::CorruptPatch("block 3".to_owned()),
        Error::PinnedToOtherPatch { pinned: "a".to_owned(), offered: "b".to_owned() },
    ];
    for err in none {
        assert!(named(&err).is_empty(), "{err}");
    }
}

/// Why a run failed is what the screen says of it: the headline of a run that was turned
/// down, and the line under "패치에 실패했습니다." of one that failed. A path into the install
/// folder in it is written from that folder on, and one anywhere else is masked.
#[test]
fn why_a_run_failed_is_what_the_screen_says_with_nothing_of_the_pc_in_it() {
    let said = |err: &Error| cause(&describe_run_error(GAME, err, false).0, &install());
    let no_room = Error::Blocked(vec![Problem::NotEnoughSpace {
        volume: "C:".to_owned(),
        needed: 37_151_000_000,
        available: 17_072_000_000,
    }]);
    assert_eq!(said(&no_room), "디스크 공간이 부족합니다.");
    assert_eq!(said(&Error::NewFileMismatch("Map001.wz".to_owned())), "새 게임 파일 검사에 실패했습니다.");
    assert_eq!(said(&Error::OriginalMismatch(vec!["Base.wz".to_owned()])), "게임 파일이 패치와 일치하지 않습니다.");
    // The system's own words of a file it could not work on are not said.
    assert_eq!(said(&not_done(r"place C:\Nexon\Maple\Data\Base.wz")), "파일 처리 중 오류가 발생했습니다.");

    // A folder that leads elsewhere stands on a line of its own under the sentence, as a file
    // does: it is listed with the files, from the install folder on, and not said in the cause.
    let linked = |dir: &str| Error::Blocked(vec![Problem::OutsideInstall { dir: PathBuf::from(dir) }]);
    let inside = linked(r"C:\Nexon\Maple\Data\Sound");
    assert_eq!(said(&inside), "설치 경로 밖으로 연결된 폴더가 있습니다.");
    assert_eq!(files_named(&inside, &install()), [r"Data\Sound"]);
    let elsewhere = linked(r"E:\kim\Maple\Data\Sound");
    assert_eq!(said(&elsewhere), "설치 경로 밖으로 연결된 폴더가 있습니다.");
    assert!(files_named(&elsewhere, &install()).is_empty());
    // A path in the cause itself is written from the install folder on. One anywhere else is
    // masked as the log masks it, down to its drive. Where it ends is not known for certain,
    // and the rest of the line goes with it.
    assert_eq!(cause(r"C:\Nexon\Maple\Data\Sound", &install()), r"Data\Sound");
    assert_eq!(cause(r"(E:\kim\Maple\Data\Sound)", &install()), "(E:<path>");
}

/// A failure that names places all over a PC: its own install folder, a user's folder and
/// another computer. What is copied of it says where in the install folder, and nothing else.
#[test]
fn what_is_copied_of_a_run_that_failed_names_nothing_of_the_pc() {
    let install = PathBuf::from(r"D:\Users\kim\Games\Maple Story");
    let blocked = Error::Blocked(vec![
        Problem::OutsideInstall { dir: install.join(r"Data\Sound") },
        Problem::FilesLocked {
            files: vec![
                install.join(r"Data\Base\Base.wz"),
                PathBuf::from(r"C:\Users\kim\Documents\Base.wz"),
                PathBuf::from(r"\\DESKTOP-KIM\games\Maple\Data\Map.wz"),
                PathBuf::from(r"\\?\D:\Users\kim\Games\Maple Story\Data\Map\Map001.wz"),
            ],
        },
    ]);
    let (message, _) = describe_run_error(GAME, &blocked, false);
    let failure = Failed {
        step: Some(Stage::VerifyInstall),
        cause: cause(&message, &install),
        files: files_named(&blocked, &install),
        ..new_file_mismatch()
    };
    let said = text("0.1.0", AT, &failure);
    assert!(said.contains(&format!("\n{}\n", row("원인", "설치 경로 밖으로 연결된 폴더가 있습니다."))), "{said}");
    assert!(said.ends_with("[관련 파일]\nData\\Sound\nData\\Base\\Base.wz\nData\\Map\\Map001.wz"), "{said}");
    let small = said.to_lowercase();
    for given_away in ["kim", "users", "games", "maple story", "desktop", ":\\", "\\\\"] {
        assert!(!small.contains(given_away), "{given_away:?} is left in {said}");
    }
}

fn live() -> Site {
    Site::of(&mfp_kms::LIVE, PathBuf::from("data"), StandIns::default(), Registered::nowhere())
}

/// The page asks for the text of a failure by the number it was shown with, and is given that
/// of the run that last ended, and of no other.
#[test]
fn the_text_of_a_failure_is_given_by_the_number_the_failure_was_shown_with() {
    let site = live();
    assert_eq!(kept(&site, 1), None);
    keep(&site, Some((1, "first".to_owned())));
    assert_eq!(kept(&site, 1).as_deref(), Some("first"));
    assert_eq!(kept(&site, 2), None);
    // The next run failed as well, and is the one there is a text of.
    keep(&site, Some((2, "second".to_owned())));
    assert_eq!((kept(&site, 1), kept(&site, 2).as_deref()), (None, Some("second")));
    // A run that went through, or was paused, leaves none.
    keep(&site, None);
    assert_eq!(kept(&site, 2), None);
}
