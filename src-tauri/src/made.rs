//! Made-up looks at an install folder and answers of the server, for the tests of the rules
//! that go by them, and the registry of a made-up PC for the tests that need a site.

use std::path::{Path, PathBuf};

use mfp_engine::stage;

use crate::flow::Run;
use crate::harness::StandIns;
use crate::scratch::Scratch;
use crate::shell::NexonSoftware;
use crate::state::{Availability, Check, CheckKind, Found, Registry, Site, Status, Target};

/// What the registry of a made-up PC says of a client's install. A test hands it to the
/// site it makes (see [`Site::of`](crate::state::Site::of)), which then asks it in Windows'
/// place: no test looks at the registry of the PC it runs on, or at the folder a real game
/// is in, and none comes out another way for what is installed there.
pub(crate) struct Registered {
    /// Where the install is registered, and at which version.
    install: Option<(PathBuf, u32)>,
    /// The registry itself names that folder.
    recorded: bool,
    /// What of Nexon's software that starts a game by its address is on the PC.
    nexon: NexonSoftware,
}

impl Registered {
    /// No install of the client is registered, and the registry gives no version: a PC
    /// the game was never installed on, or one whose game is a copy the registry knows
    /// nothing of. Nor is any of Nexon's software that starts a game by its address there.
    pub(crate) fn nowhere() -> Box<Registered> {
        Box::new(Registered { install: None, recorded: false, nexon: NexonSoftware::NoManager })
    }

    /// The client's install is registered at `dir`, with `version` as what the registry
    /// gives for it: the install nobody had to pick. Neither Nexon Game Manager nor Nexon Plug
    /// is there.
    pub(crate) fn at(dir: &Path, version: u32) -> Box<Registered> {
        let install = Some((dir.to_path_buf(), version));
        Box::new(Registered { install, recorded: true, nexon: NexonSoftware::NoManager })
    }

    /// The same PC with Nexon Game Manager and Nexon Plug on it.
    pub(crate) fn with_nexon_plug(self: Box<Self>) -> Box<Self> {
        self.with_nexon_software(NexonSoftware::Plug)
    }

    /// The same PC with `nexon` of Nexon's software on it.
    pub(crate) fn with_nexon_software(mut self: Box<Self>, nexon: NexonSoftware) -> Box<Self> {
        self.nexon = nexon;
        self
    }

    /// The same PC with nothing in the registry about the install: it was only found in the
    /// folder the installer uses by default.
    pub(crate) fn unrecorded(mut self: Box<Self>) -> Box<Self> {
        self.recorded = false;
        self
    }
}

impl Registry for Registered {
    fn install_dir(&self) -> Option<PathBuf> {
        self.install.as_ref().map(|(dir, _)| dir.clone())
    }

    fn version(&self) -> Option<u32> {
        self.install.as_ref().map(|(_, version)| *version)
    }

    fn recorded(&self) -> bool {
        self.recorded
    }

    fn nexon_software(&self) -> NexonSoftware {
        self.nexon
    }
}

/// A program file that carries `version` as its file version, as the game's own program
/// does, and is nothing else: the headers of a Windows program, and a section with the one
/// resource that says the version. Windows reads the version from it like from any other.
pub(crate) fn program_carrying(version: [u16; 4]) -> Vec<u8> {
    const SECTION_AT: u32 = 0x200;
    const LOADED_AT: u32 = 0x1000;
    // The resource: its own name, and the fixed part with the version, twice: of the file
    // and of the product.
    let [a, b, c, d] = version.map(u32::from);
    let mut said: Vec<u8> = [92u16, 52, 0].iter().flat_map(|half| half.to_le_bytes()).collect();
    said.extend("VS_VERSION_INFO\0".encode_utf16().flat_map(u16::to_le_bytes));
    said.resize(40, 0);
    let halves = [a << 16 | b, c << 16 | d];
    let fixed = [0xFEEF_04BD, 0x1_0000, halves[0], halves[1], halves[0], halves[1], 0x3F, 0, 0x4_0004, 1, 0, 0, 0];
    said.extend(fixed.iter().flat_map(|word| word.to_le_bytes()));
    // Three folders, one in the other (the kind of the resource, its number, its language),
    // and the place of the resource.
    let mut section: Vec<u8> = Vec::new();
    for (id, next) in [(16u32, 0x8000_0018u32), (1, 0x8000_0030), (0x409, 0x48)] {
        section.extend([0u32, 0, 0, 1 << 16, id, next].iter().flat_map(|word| word.to_le_bytes()));
    }
    section.extend([LOADED_AT + 88, said.len() as u32, 0, 0].iter().flat_map(|word| word.to_le_bytes()));
    section.extend(&said);

    let mut file = vec![0u8; SECTION_AT as usize + 0x200];
    let mut put = |at: usize, bytes: &[u8]| file[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, b"MZ");
    put(0x3C, &0x40u32.to_le_bytes());
    put(0x40, b"PE\0\0");
    // A program for 64-bit Windows with one section, and 240 bytes of header after this one.
    for (at, half) in
        [(0x44, 0x8664u16), (0x46, 1), (0x54, 240), (0x56, 0x22), (0x58, 0x20B), (0x80, 6), (0x88, 6), (0x9C, 3)]
    {
        put(at, &half.to_le_bytes());
    }
    let sizes =
        [(0x70, 0x4000_0000u32), (0x74, 1), (0x78, LOADED_AT), (0x7C, 0x200), (0x90, 0x2000), (0x94, SECTION_AT)];
    for (at, word) in sizes {
        put(at, &word.to_le_bytes());
    }
    put(0xC4, &16u32.to_le_bytes());
    // The third of the sixteen tables is that of the resources.
    put(0xD8, &LOADED_AT.to_le_bytes());
    put(0xDC, &(section.len() as u32).to_le_bytes());
    put(0x148, b".rsrc");
    let place = [section.len() as u32, LOADED_AT, 0x200, SECTION_AT];
    put(0x150, &place.iter().flat_map(|word| word.to_le_bytes()).collect::<Vec<u8>>());
    put(0x16C, &0x4000_0040u32.to_le_bytes());
    put(SECTION_AT as usize, &section);
    file
}

/// The live game's site on a made-up PC whose game folder is in `scratch`, registered at
/// 1.2.900, where a check has found the patch to 1.2.422 for the folder as it is, with a file
/// 1000 bytes long. Hands back the site, the folder, that patch, and where a run keeps its
/// file while it is at it: nothing is there yet.
pub(crate) fn patch_found_in(scratch: &Scratch) -> (Site, PathBuf, Target, PathBuf) {
    let install = scratch.0.join("game");
    std::fs::create_dir_all(install.join("Data")).unwrap();
    std::fs::write(install.join(mfp_kms::LIVE.game_program), b"the game").unwrap();
    let site = Site::of(&mfp_kms::LIVE, scratch.0.join("data"), StandIns::default(), Registered::at(&install, 900));
    let target = Target { size: 1000, ..target("Ver 1.2.422") };
    *site.found.lock().unwrap() = Some(Found {
        install: install.clone(),
        mark: None,
        version: 421,
        main: true,
        newest_minor: 1,
        newest: None,
        target: Some(target.clone()),
        latest: "Ver 1.2.422".to_owned(),
        error: None,
    });
    let dest = stage::Dirs::new(&install).download().join(&target.file_name);
    (site, install, target, dest)
}

/// Addresses the user gives for a patch, each another than that of the patch a check finds
/// (see [`target`]): the tests of the rules for a run by address tell them apart by these.
pub(crate) const GIVEN: &str = "https://maplestory.dn.nexoncdn.co.kr/Patch/00422/00420to00422.patch";
pub(crate) const GIVEN_OTHER: &str = "https://maplestory.dn.nexoncdn.co.kr/Patch/00424/00420to00424.patch";
pub(crate) const GIVEN_ANOTHER: &str = "https://maplestory.dn.nexoncdn.co.kr/Patch/00423/00420to00423.patch";
pub(crate) const GIVEN_WRONG: &str = "https://maplestory.dn.nexoncdn.co.kr/Patch/00425/00420to00425.patch";
pub(crate) const GIVEN_BEFORE: &str = "https://maplestory.dn.nexoncdn.co.kr/Patch/00421/00420to00421.patch";

/// What a look finds at `dir`, with the checks it made.
pub(crate) fn folder(dir: Option<&str>, checks: Vec<Check>) -> Status {
    Status {
        install_dir: dir.map(str::to_owned),
        version: None,
        known_at: None,
        last_patch: None,
        next_address: None,
        checks,
        custom_dir: false,
        leftover: None,
        resumable: false,
        resume_address: None,
        resume_percent: None,
        half_patched: false,
        unreadable_journal: false,
        putting_back: false,
        unread_patch: None,
        by_press_only: false,
        room: None,
        immediate_fits: None,
    }
}

/// What a look finds of the game installed at `dir`, at version 1.2.421, with nothing in
/// the way of a patch.
pub(crate) fn game_at(dir: &str) -> Status {
    let checks = vec![
        Check::passed(CheckKind::Folder, dir),
        Check::passed(CheckKind::Running, "").quiet(),
        Check::passed(CheckKind::Writable, "").quiet(),
        Check::passed(CheckKind::Space, "160.0GB"),
    ];
    Status { version: Some("1.2.421".to_owned()), ..folder(Some(dir), checks) }
}

/// The same folder with `check` in the place of the check of its kind.
fn with_check(mut status: Status, check: Check) -> Status {
    match status.checks.iter_mut().find(|known| known.kind == check.kind) {
        Some(known) => *known = check,
        None => status.checks.push(check),
    }
    status
}

/// The same folder with the game open in it.
pub(crate) fn game_open(status: Status) -> Status {
    with_check(status, Check::game_open("메이플스토리"))
}

/// The same folder on a drive without the room for the patch file.
pub(crate) fn short_of_room(status: Status) -> Status {
    let message = "디스크 공간이 부족합니다.\nC: 드라이브의 여유 공간을 3.1GB 이상 확보해 주세요(현재 1.2GB).";
    with_check(status, Check::failed(CheckKind::Space, "C: 필요 3.1GB · 여유 1.2GB", message))
}

/// What the immediate way asks the drive to have free for the main patch of the rehearsal,
/// 1.2.420 to 1.2.421, and what the usual way asks for it.
const IMMEDIATE_NEEDS: u64 = 4_503_574_237;
const USUAL_NEEDS: u64 = 37_046_832_669;
/// What the drive of [`room_for_immediate_only`] has free: 15.8 GB, as the screen says it.
const FREE: u64 = 17_000_000_000;

/// The same folder with the patch file on this PC and read, on an NTFS drive with 15.8 GB
/// free: short of the room the usual way asks for, with the room the immediate way asks for.
pub(crate) fn room_for_immediate_only(status: Status) -> Status {
    let message = "디스크 공간이 부족합니다.\nC: 드라이브의 여유 공간을 34.6GB 이상 확보해 주세요(현재 15.8GB).";
    let short = Check::failed(CheckKind::Space, "C: 필요 34.6GB · 여유 15.8GB", message);
    let room = Some((USUAL_NEEDS, IMMEDIATE_NEEDS));
    Status { room, immediate_fits: Some((IMMEDIATE_NEEDS, FREE)), ..with_check(status, short) }
}

/// What a look finds of a folder at `dir` that the game is not in.
pub(crate) fn no_game_at(dir: &str) -> Status {
    let not_one =
        Check::failed(CheckKind::Folder, format!("{dir} · 설치 경로 아님"), "메이플스토리 설치 경로가 아닙니다.");
    Status { custom_dir: true, ..folder(Some(dir), vec![not_one]) }
}

/// What a look finds when the game is not installed and no folder was picked.
pub(crate) fn no_install() -> Status {
    let none = Check::failed(CheckKind::Folder, "찾을 수 없음", "메이플스토리 설치 경로를 찾을 수 없습니다.");
    folder(None, vec![none])
}

/// The same folder with a run left unfinished in it, which can be continued: of the patch
/// at `address` when the user had given one, and as far along as `percent`.
pub(crate) fn resumable(status: Status, address: Option<&str>, percent: Option<f64>) -> Status {
    Status {
        resumable: true,
        resume_address: address.map(str::to_owned),
        resume_percent: percent,
        leftover: Some("12.3GB".to_owned()),
        ..status
    }
}

/// The same folder left partly new by a run that replaced game files as it built them.
pub(crate) fn half_patched(status: Status, address: Option<&str>, percent: Option<f64>) -> Status {
    Status { half_patched: true, version: None, ..resumable(status, address, percent) }
}

/// The same folder with an apply cut off in it whose record cannot be read: nothing to go on
/// with, and what the run left still there.
pub(crate) fn journal_unreadable(status: Status) -> Status {
    let message = "이전 패치 작업 기록이 손상되었습니다.\n공식 런처로 게임을 복구해 주세요.";
    let status = with_check(status, Check::failed(CheckKind::Recovery, "작업 기록 손상", message));
    Status { unreadable_journal: true, leftover: Some("12.3GB".to_owned()), version: None, ..status }
}

/// The patch from the server that leads to `label`.
pub(crate) fn target(label: &str) -> Target {
    Target {
        label: label.to_owned(),
        size: 1_288_490_189,
        url: "https://maplestory.dn.nexoncdn.co.kr/Patch/00422/00421to00422.patch".to_owned(),
        file_name: "00421to00422.patch".to_owned(),
        version: 422,
        minor: None,
    }
}

/// The answer of a check that found the patch to `label` for the install.
pub(crate) fn patch_to(label: &str) -> Availability {
    Availability { target: Some(target(label)), latest: Some(label.to_owned()), error: None }
}

/// The answer of a check that found a minor patch for the install, which leads to minor
/// `minor` of the version it is at: `label` is that version with the minor behind it.
pub(crate) fn minor_patch_to(label: &str, minor: u32) -> Availability {
    let target = Target { version: 421, minor: Some(minor), ..target(label) };
    Availability { target: Some(target), latest: Some(label.to_owned()), error: None }
}

/// The answer of a check that found the install at the newest version, `latest`.
pub(crate) fn up_to_date(latest: &str) -> Availability {
    Availability { target: None, latest: Some(latest.to_owned()), error: None }
}

/// The answer of a check that could not be made, for the reason `error`.
pub(crate) fn errored(error: &str) -> Availability {
    Availability { error: Some(error.to_owned()), ..Availability::nothing() }
}

/// A run of the patch from the server to `label`, or of the one at the address `source`,
/// that has said nothing yet.
pub(crate) fn run_of(source: Option<&str>, label: Option<&str>) -> Run {
    Run {
        source: source.map(str::to_owned),
        label: label.map(str::to_owned),
        leaving: false,
        asking: false,
        asked_at: None,
        percent: 0.0,
        step: None,
        done: 0,
        total: 0,
        worked: 0,
        activity: String::new(),
        file: None,
        failure: None,
        status: "",
        refused: false,
        short_of_room: false,
        offered: false,
        took: 0,
        files: 0,
    }
}
