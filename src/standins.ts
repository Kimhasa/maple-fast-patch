// Stand-in screens, so that the page can be worked on and looked at in a browser. Nothing
// is patched. Which one shows is chosen by the address: `http://localhost:1420/#paused`.

import {
  defaultSettings,
  type Answer,
  type AppView,
  type Checking,
  type Diagnosis,
  type Lamp,
  type LastPatch,
  type PatchAlert,
  type Refusal,
  type Row,
  type Run,
  type ServerId,
  type SiteView,
  type StartWay,
} from "./types";

/** False when the page is opened in a plain browser (`yarn dev`) instead of the app. */
export const inApp = "__TAURI_INTERNALS__" in window;

const folder: Row = { kind: "folder", label: "설치 경로", ok: true, detail: "C:\\Nexon\\Maple", message: "" };
const space: Row = { kind: "space", label: "여유 공간", ok: true, detail: "160.0GB", message: "" };
const patchFile: Row = {
  kind: "patchFile",
  label: "패치 파일",
  ok: true,
  detail: "00421to00422.patch · 1,229MB",
  message: "",
};
/** Where the live game's patch to 1.2.422 is published, and the test world's to 1.2.208. */
const patchAt = "https://maplestory.dn.nexoncdn.co.kr/Patch/00422/00421to00422.patch";
const testPatchAt = "https://maplestory.dn.nexoncdn.co.kr/PatchT/01208/01207to01208.patch";
const noPatchFile: Row = { ...patchFile, ok: null, detail: "" };
/** The game is open: the line asks for it to be closed, and a dialog asks the same. */
const gameOpen: Row = {
  kind: "running",
  label: "메이플스토리를 종료한 후 실행해 주세요.",
  ok: false,
  detail: "",
  message: "메이플스토리를 종료한 후 실행해 주세요.",
};
const notRestored: Row = {
  kind: "recovery",
  label: "패치 복구",
  ok: false,
  detail: "복구 실패",
  message: "이전 패치를 복구하지 못했습니다.",
};
const journalUnreadable: Row = {
  kind: "recovery",
  label: "패치 복구",
  ok: false,
  detail: "작업 기록 손상",
  message: "이전 패치 작업 기록이 손상되었습니다.\n공식 런처로 게임을 복구해 주세요.",
};
const leftover: Row = { kind: "leftover", label: "이전 패치 작업", ok: null, detail: "12.3GB", message: "" };
const notWritable: Row = {
  kind: "writable",
  label: "쓰기 권한",
  ok: false,
  detail: "파일 쓰기 불가",
  message: "설치 경로에 파일을 쓸 수 없습니다.",
};
/** The line a client's page has of a PC that is no ordinary one: here a seat in a PC room. */
const atSeat: Row = { kind: "diagnosis", label: "PC 검사", ok: null, detail: "노하드 PC방 좌석", message: "" };
/** The same line of a PC that puts its disk back at every start, which is the longer of the two. */
const restoring: Row = { ...atSeat, detail: "복구 프로그램이 있는 PC" };
/**
 * The report of an ordinary PC after the check the app has made by itself, as the diagnostic's
 * library writes it for the app: the text of one of its own samples, letter for letter. The
 * line to Nexon's server is timed by that check, and the report says how fast it is.
 */
const homeReport = String.raw`Maple Fast Patch 0.1.0 · 2026.11.27 01:36

[검사 요약]
전체 검사 결과    정상
패치 가능 여부    가능
패치 공간         충분 (D: 여유 200.0GB · 필요 36.5GB)
패치 유지 여부    가능

[PC 환경]
사용 장소         일반 PC
디스크 유형       PC 내장 디스크
게임 저장 위치    이 PC의 디스크
운영체제          Windows 11 Pro (26200) · 64비트
CPU               Intel Core i7-11800H · 8코어 16스레드
메모리            15.8GB
실행 권한         일반 사용자 · UAC 활성화
WebView2          158.0.4370.33

[디스크 환경]
C: 시스템         Micron MTFDKBA512TFH · NVMe · NTFS
                  여유 79.4GB / 전체 475.6GB
D: 게임           Samsung SSD 980 1TB · NVMe · NTFS
                  여유 200.0GB / 전체 931.5GB
디스크 구성       C:, D: 각각 별도 디스크

[게임 설치 상태]
게임 이름         메이플스토리
설치 경로         D:\Games\Maple
현재 게임 버전    Ver 1.2.421 마이너버전(4)
최신 게임 버전    Ver 1.2.421 마이너버전(4)
설치 용량         63.4GB
전체 파일 개수    1,225개

[게임 파일 검사]
검사 기준         파일 크기 비교
검사 대상 버전    Ver 1.2.421 마이너버전(4)
정상 파일         1,212개
변경 파일         없음
누락 파일         없음
검사 제외 파일    13개

[네트워크 환경]
연결 방식         Wi-Fi
네트워크 속도     2.4Gbps
다운로드 속도     42MB/s
응답 지연 시간    8.3ms

[성능 측정]
디스크 읽기 속도  2,150MB/s
반복 읽기 속도    2,230MB/s

[패치 환경 검사]
설치 폴더 쓰기    성공
임시 파일 삭제    성공
잔여 파일         없음

[환경 분석]
PC 유형 근거      이 PC의 NVMe 디스크에 설치
패치 판정 근거    D: 여유 200.0GB · 설치 폴더 쓰기 성공
유지 판정 근거    노하드·복구 프로그램 없음

[검사 기록]
검사 소요 시간    0.4초
PC 정보 전송      없음`;
/**
 * The report of a seat in a PC room that reads its game over the network, with every step
 * the diagnostic has run, the ones that write included: the text of another of the library's
 * samples, under the first line it writes for the app.
 */
const seatReport = String.raw`Maple Fast Patch 0.1.0 · 2026.11.26 23:49

[검사 요약]
전체 검사 결과    주의
패치 가능 여부    가능
패치 공간         충분 (G: 여유 305.2GB · 필요 36.5GB)
패치 유지 여부    불가 · 재부팅·로그아웃 시 초기화
자리 이동         다시 패치 필요

[PC 환경]
사용 장소         PC방
디스크 유형       노하드(서버 디스크 방식)
게임 저장 위치    매장 서버(네트워크)
운영체제          Windows 10 Pro (19045) · 64비트
CPU               Intel Core i5-12400F · 6코어 12스레드
메모리            31.8GB
실행 권한         관리자 · UAC 비활성화
WebView2          158.0.4370.33

[디스크 환경]
C: 시스템         NSM 22H2-H610 232GB · Fibre Channel · NTFS
                  여유 154.0GB / 전체 200.0GB
G: 게임           NSM Logical_G 3722GB · Fibre Channel · NTFS
                  여유 305.2GB / 전체 3,722.7GB
D: 기타           NSM 22H2-H610 232GB · Fibre Channel · NTFS
                  여유 32.8GB / 전체 32.9GB
디스크 구성       C:, D: 같은 디스크 · G: 별도 디스크

[게임 설치 상태]
게임 이름         메이플스토리
설치 경로         G:\Gamez\Maple
현재 게임 버전    Ver 1.2.421 마이너버전(4)
최신 게임 버전    Ver 1.2.421 마이너버전(4)
설치 용량         63.4GB
전체 파일 개수    1,225개

[게임 파일 검사]
검사 기준         파일 내용 비교(전체)
검사 대상 버전    Ver 1.2.421 마이너버전(4)
정상 파일         1,212개
변경 파일         없음
누락 파일         없음
검사 제외 파일    13개
검사 시간         9분 46초 · 63.3GB

[네트워크 환경]
연결 방식         유선 LAN
네트워크 속도     1Gbps
다운로드 속도     37MB/s
응답 지연 시간    4.7ms

[성능 측정]
디스크 읽기 속도  106MB/s
반복 읽기 속도    104MB/s

[패치 환경 검사]
설치 폴더 쓰기    성공
임시 파일 삭제    성공
잔여 파일         없음
G: 쓰기 검사      1.0GB · 199MB/s (처음 1,799 → 끝 105)
C: 쓰기 검사      1.0GB · 114MB/s
D: 쓰기 검사      1.0GB · 112MB/s
한도 검사         G: 4.0GB · 138MB/s (처음 1,291 → 끝 107)
                  4.0GB에서 중단 · 속도 급감
메모리 변화       쓰기 중 최대 183MB 감소

[환경 분석]
PC 유형 근거      Fibre Channel 디스크 · NSM 디스크 · PicaigreenClient.exe,
                  PicaVncSvc.exe, pmclient.exe · iScsiPrt
읽기 속도 분석    네트워크 전송 속도와 유사한 읽기 패턴
패치 판정 근거    쓰기 후반 속도가 네트워크 전송 속도와 유사
                  쓰기 중 메모리 162MB 감소 · 한도 검사 4.0GB에서 중단
유지 판정 근거    노하드 좌석은 재부팅·로그아웃 시 변경 내용 초기화

[검사 기록]
검사 소요 시간    12분 51초 (기본 검사 4.7초)
G: 설치 폴더      임시 파일 1.0GB / 4.0GB 생성 후 삭제
C: 임시 폴더      mfp-check-tmp에 1.0GB 생성 후 삭제
D: 임시 폴더      mfp-check-tmp에 1.0GB 생성 후 삭제
PC 정보 전송      없음`;
/**
 * The report of a PC that has the game on its own disk and runs a program that puts the disk
 * back at every start: the ordinary PC's sample, with the lines such a program changes as the
 * library writes them.
 */
const restoreReport = homeReport
  .replace("전체 검사 결과    정상", "전체 검사 결과    주의")
  .replace("패치 유지 여부    가능", "패치 유지 여부    확인 불가")
  .replace("디스크 유형       PC 내장 디스크", "디스크 유형       복구 프로그램 사용")
  .replace("PC 유형 근거      이 PC의 NVMe 디스크에 설치", "PC 유형 근거      이 PC의 NVMe 디스크에 설치 · DFServ.exe")
  .replace(
    "유지 판정 근거    노하드·복구 프로그램 없음",
    "유지 판정 근거    DFServ.exe 실행 중 · 게임 디스크의 복구 제외 여부 미확인",
  );
/** The seat's report of the test world, which the seat has in a folder of its own. */
const testSeatReport = seatReport
  .replace("게임 이름         메이플스토리", "게임 이름         메이플스토리 테스트월드")
  .replace(String.raw`설치 경로         G:\Gamez\Maple`, String.raw`설치 경로         G:\Gamez\MapleT`)
  .replaceAll("Ver 1.2.421 마이너버전(4)", "Ver 1.2.208");
/**
 * What the page is told of a diagnosis that came to `report`, with the three answers the
 * library gives for it. Those are in everyday words of the library's own, which the report
 * does not have. The report is the library's as it is: its first line names the app and its
 * version, and the backend puts nothing before it.
 */
const diagnosed = (report: string, answers: Answer[]): Diagnosis => ({
  working: false,
  checking: false,
  canCheck: true,
  answers,
  report,
});
const atHome = diagnosed(homeReport, [
  { title: "클라이언트 패치", answer: "가능", reason: "여유 공간 충분(200GB)", tone: "good" },
  { title: "PC 종류", answer: "일반 PC", reason: "게임이 이 PC의 디스크에 설치됨", tone: "" },
  { title: "재부팅 후", answer: "패치 유지", reason: "이 PC의 디스크에 저장됨", tone: "good" },
]);
/** Every file of the game was read for the seat's report: no check of them is left to offer. */
const seatDiagnosis: Diagnosis = {
  ...diagnosed(seatReport, [
    { title: "클라이언트 패치", answer: "가능", reason: "매장 서버 쓰기 공간 부족 시 중단", tone: "caution" },
    {
      title: "PC 종류",
      answer: "노하드 PC방 좌석",
      reason: "매장 서버의 게임 디스크 사용",
      tone: "",
    },
    { title: "재부팅 후", answer: "패치 초기화", reason: "재부팅·자리 이동 시 다시 패치 필요", tone: "caution" },
  ]),
  canCheck: false,
};
const restoreDiagnosis = diagnosed(restoreReport, [
  { title: "클라이언트 패치", answer: "가능", reason: "여유 공간 충분(200GB)", tone: "caution" },
  {
    title: "PC 종류",
    answer: "복구 프로그램이 있는 PC",
    reason: "재부팅 시 변경 내용을 되돌리는 프로그램 실행 중",
    tone: "",
  },
  { title: "재부팅 후", answer: "확인 불가", reason: "복구 프로그램 설정에 따라 다름", tone: "" },
]);
/** The live game's server with no maintenance underway and none announced. */
const openLamp: Lamp = {
  open: true,
  extended: false,
  until: null,
  ends: null,
  starts: null,
  notice: false,
  season: true,
};
/** The moment that is so many hours, minutes and seconds from now, for the page to count down to. */
const fromNow = (hours: number, minutes: number, seconds: number) =>
  Date.now() + ((hours * 60 + minutes) * 60 + seconds) * 1000;
/** A maintenance announced for later today, with its notice. */
const announcedLamp: Lamp = { ...openLamp, starts: "04:00", notice: true };
/** A maintenance announced for another day: the date comes before the time, as the end of one is written then. */
const tomorrowLamp: Lamp = { ...openLamp, starts: "2026.11.28 04:00", notice: true };
/** A maintenance underway, until 10:00, with its notice. */
const closedLamp: Lamp = { ...openLamp, open: false, until: "10:00", ends: fromNow(2, 13, 5), notice: true };
/** The same, extended until noon. */
const extendedLamp: Lamp = { ...closedLamp, extended: true, until: "12:00", ends: fromNow(1, 40, 12) };
/** The same, extended into the next day: the longest the line says of one. */
const overnightLamp: Lamp = { ...extendedLamp, until: "2026.11.28 12:00", ends: fromNow(10, 13, 5) };
/** A check of the test world's channels, until ten past four. */
const testClosedLamp: Lamp = { ...closedLamp, until: "16:10", ends: fromNow(0, 12, 30) };
/**
 * The last patch this app applied to the live game's folder, finished at 01:19 on the 27th of
 * November by the clock of the PC the page is looked at on, whatever day that is. The line
 * already shows the version it led to.
 */
const patchedHere: LastPatch = { version: null, at: new Date(2026, 10, 27, 1, 19).getTime() };
/** The test world's own, the afternoon before. */
const testPatchedHere: LastPatch = { version: null, at: new Date(2026, 10, 26, 16, 2).getTime() };
/** The files of the live game that the patch on the screen `#mismatch` was not made for. */
const mismatched = [
  "Map001.wz",
  "Map002.wz",
  "Map003.wz",
  "Mob001.wz",
  "Npc001.wz",
  "String.wz",
  "Mob002.wz",
  "Npc002.wz",
  "Skill000.wz",
  "Skill001.wz",
  "Skill002.wz",
  "Item.wz",
  "Etc.wz",
  "Quest.wz",
  "Effect.wz",
  "UI.wz",
  "Sound000.wz",
  "Sound001.wz",
  "Character.wz",
  "Morph.wz",
];
/** A run building the new files, at 72% of the 700 MB of Map001.wz. */
const building: Run = {
  asking: false,
  step: "rebuild",
  done: 6_442_450_944,
  total: 15_032_385_536,
  worked: 6_442_450_944,
  activity: "생성 중: Map001.wz",
  file: { done: 528_482_304, total: 734_003_200 },
  failure: null,
};
/** The same run once it has ended, paused or failed or done: no file is being worked on. */
const stopped: Run = { ...building, file: null };
/** A game folder with the patch to 1.2.422 on the server and nothing in the way. */
const withPatch: SiteView = {
  server: "live",
  rev: 1,
  title: "메이플스토리",
  current: "Ver 1.2.421",
  lastPatch: null,
  latest: "Ver 1.2.422",
  patchAddress: patchAt,
  checkedAt: Date.now(),
  lamp: openLamp,
  rows: [folder, space, patchFile],
  customDir: false,
  halfPatched: false,
  discardAsks: false,
  phase: "ready",
  run: null,
  percent: 0,
  status: "새 클라이언트 패치 있음",
  statusBad: false,
  busy: false,
  summary: null,
  button: { kind: "download", enabled: true, primary: true },
  immediateOffer: null,
  locked: null,
  diagnosis: atHome,
};
/**
 * A run that went the usual way and was turned down for room once the game's files had been
 * checked, on a drive with `free` free, as the dialog says it.
 */
const refusedWith = (free: string): Partial<SiteView> => ({
  phase: "failed",
  run: {
    ...stopped,
    step: "verifyInstall",
    done: 6_227_702_579,
    total: 6_227_702_579,
    worked: 6_227_702_579,
    activity: "검사 중: Map001.wz",
    failure: {
      id: 1,
      title: "디스크 공간이 부족합니다.",
      message: `C: 드라이브의 여유 공간을 34.6GB 이상 확보해 주세요(현재 ${free}).`,
      details: [],
    },
  },
  percent: 45,
  status: "패치 불가",
  statusBad: true,
  button: { kind: "retry", enabled: true, primary: true },
});
/** The same on a drive with 15.8 GB free. */
const refusedForRoom = refusedWith("15.8GB");
/** The same, where the immediate way has the room the usual way is short of: it asks for `need`. */
const offering = (refused: Partial<SiteView>, need: string): Partial<SiteView> => ({
  ...refused,
  immediateOffer: `즉시 패치 필요 공간: ${need}`,
  button: { kind: "immediate", enabled: true, primary: true },
});
/** The game at a seat in a PC room, up to date. Its page says in a line what kind of PC this is. */
const seated: Partial<SiteView> = {
  current: "Ver 1.2.421 마이너버전(4)",
  latest: "Ver 1.2.421 마이너버전(4)",
  rows: [{ ...folder, detail: "G:\\Gamez\\Maple" }, { ...space, detail: "305.2GB" }, noPatchFile, atSeat],
  percent: 100,
  status: "최신 버전",
  button: { kind: "launch", enabled: true, primary: true },
  diagnosis: seatDiagnosis,
};
const scripted: Record<string, Partial<SiteView>> = {
  patch: {},
  seat: seated,
  // The game's files are being checked at the seat. How far that is, `browserChecking` says.
  filecheck: { ...seated, diagnosis: { ...seatDiagnosis, checking: true } },
  // A PC that puts its disk back at every start, with a run left unfinished: five lines and
  // the one of the way of patching, drawn closer together, and the buttons in them smaller.
  restore: {
    rows: [{ ...folder, detail: "D:\\Games\\Maple" }, { ...space, detail: "200.0GB" }, leftover, patchFile, restoring],
    percent: 41,
    status: "중단된 패치 있음",
    button: { kind: "resume", enabled: true, primary: true },
    diagnosis: restoreDiagnosis,
  },
  // The first check of the PC is at work: nothing has been found to show yet.
  diagnosing: { diagnosis: { working: true, checking: false, canCheck: false, answers: [], report: "" } },
  // A minor patch within the version that is installed.
  minor: {
    current: "Ver 1.2.421 마이너버전(3)",
    latest: "Ver 1.2.421 마이너버전(4)",
    patchAddress: "https://maplestory.dn.nexoncdn.co.kr/Patch/00421/Minor/03to04.patch",
    rows: [folder, space, { ...patchFile, detail: "03to04.patch · 187MB" }],
    status: "새 마이너 패치 있음",
  },
  checking: {
    latest: null,
    checkedAt: null,
    rows: [folder, space, noPatchFile],
    status: "최신 버전 확인 중",
    busy: true,
    button: { kind: "download", enabled: false, primary: false },
  },
  uptodate: {
    latest: "Ver 1.2.421",
    rows: [folder, space, noPatchFile],
    percent: 100,
    status: "최신 버전",
    button: { kind: "launch", enabled: true, primary: true },
  },
  outdated: { status: "앱 업데이트 필요" },
  // This app patched the folder last, to the version the line shows: when, and nothing more.
  recent: {
    lastPatch: patchedHere,
    latest: "Ver 1.2.421",
    rows: [folder, space, noPatchFile],
    percent: 100,
    status: "최신 버전",
    button: { kind: "launch", enabled: true, primary: true },
  },
  // The line shows another version than the one this app last patched the folder to: that one
  // is said as well. Every line of the ready screen with it, under the longest versions.
  recentfull: {
    current: "Ver 1.2.421 마이너버전(4)",
    lastPatch: { ...patchedHere, version: "Ver 1.2.421 마이너버전(3)" },
    latest: "Ver 1.2.422 마이너버전(9)",
    rows: [folder, gameOpen, notWritable, space, notRestored, leftover, patchFile, atSeat],
    lamp: tomorrowLamp,
    percent: 41,
    status: "패치 불가",
    statusBad: true,
    button: { kind: "resume", enabled: true, primary: false },
    diagnosis: seatDiagnosis,
  },
  picked: { customDir: true, rows: [{ ...folder, detail: "D:\\Games\\MapleStory" }, space, patchFile] },
  // A maintenance announced for later today, and for another day: when it begins, and its notice.
  announced: { lamp: announcedLamp },
  tomorrow: { lamp: tomorrowLamp },
  maintenance: { lamp: closedLamp },
  extended: { lamp: extendedLamp },
  // Its last seconds. Nothing is said in a browser, so what it counts down to comes and stays.
  lastseconds: { lamp: { ...closedLamp, ends: fromNow(0, 0, 5) } },
  // Extended past the end it was given, with no new one: no time, and its notice all the same.
  untimed: { lamp: { ...extendedLamp, until: null, ends: null } },
  blocked: {
    rows: [folder, gameOpen, space, patchFile],
    status: "패치 불가",
    statusBad: true,
    button: { kind: "download", enabled: true, primary: false },
  },
  // The patch file is on the PC, and a run of it needs more room than the drive has by the
  // way of patching that is chosen.
  noroom: {
    rows: [
      folder,
      {
        ...space,
        ok: false,
        detail: "C: 필요 34.6GB · 여유 15.8GB",
        message: "디스크 공간이 부족합니다.\nC: 드라이브의 여유 공간을 34.6GB 이상 확보해 주세요(현재 15.8GB).",
      },
      leftover,
      patchFile,
    ],
    percent: 12,
    status: "패치 불가",
    statusBad: true,
    button: { kind: "resume", enabled: true, primary: false },
  },
  // 즉시 패치 is chosen on a drive that is not NTFS: no run begins there that way.
  notntfs: {
    rows: [
      folder,
      space,
      {
        kind: "way",
        label: "패치 방식",
        ok: false,
        detail: "즉시 패치 불가",
        message: "즉시 패치는 NTFS 드라이브에서만 사용할 수 있습니다.",
      },
      patchFile,
    ],
    status: "패치 불가",
    statusBad: true,
    button: { kind: "download", enabled: true, primary: false },
  },
  leftover: {
    rows: [folder, space, leftover, patchFile],
    percent: 41,
    status: "중단된 패치 있음",
    button: { kind: "resume", enabled: true, primary: true },
  },
  tight: {
    rows: [folder, gameOpen, space, notRestored, leftover, patchFile],
    percent: 41,
    status: "패치 불가",
    statusBad: true,
    button: { kind: "resume", enabled: true, primary: false },
  },
  // Every line a ready screen can have at once, at a seat in a PC room: nine with the one
  // where the way of patching is chosen.
  full: {
    rows: [folder, gameOpen, notWritable, space, notRestored, leftover, patchFile, atSeat],
    percent: 41,
    status: "패치 불가",
    statusBad: true,
    button: { kind: "resume", enabled: true, primary: false },
    diagnosis: seatDiagnosis,
  },
  halfpatched: {
    current: null,
    rows: [folder, space, leftover, patchFile],
    halfPatched: true,
    discardAsks: true,
    percent: 41,
    status: "중단된 패치 있음",
    button: { kind: "resume", enabled: true, primary: true },
  },
  // An apply was cut off and the folder is being put back as it was: nothing is said of the
  // folder until it is.
  puttingback: {
    current: null,
    latest: null,
    patchAddress: "",
    checkedAt: null,
    rows: [folder, space, leftover, noPatchFile],
    status: "이전 패치 복구 대기",
    busy: true,
    button: { kind: "checkAgain", enabled: false, primary: false },
  },
  // An apply was cut off, its record cannot be read and the folder could not be put back
  // without it: nothing to go on with, and what the run left can only be removed as it is.
  journal: {
    current: null,
    latest: null,
    patchAddress: "",
    checkedAt: null,
    rows: [folder, space, journalUnreadable, leftover, noPatchFile],
    discardAsks: true,
    status: "작업 기록 손상",
    statusBad: true,
    button: { kind: "checkAgain", enabled: true, primary: false },
  },
  notinstalled: {
    current: null,
    latest: null,
    patchAddress: "",
    checkedAt: null,
    lamp: null,
    rows: [{ ...folder, ok: false, detail: "찾을 수 없음", message: "메이플스토리 설치 경로를 찾을 수 없습니다." }],
    percent: null,
    status: "설치 경로 미확인",
    statusBad: true,
    button: { kind: "install", enabled: true, primary: true },
    diagnosis: null,
  },
  failedcheck: {
    rows: [folder, space, noPatchFile],
    status: "서버 요청 실패",
    statusBad: true,
    button: { kind: "checkAgain", enabled: true, primary: false },
  },
  running: {
    phase: "running",
    run: building,
    percent: 61.5,
    status: "새 게임 파일 생성 중",
    button: { kind: "pause", enabled: true, primary: false },
  },
  // The same during a maintenance, which is when a patch is usually applied: the time until its
  // end, and in the footer the time the patch still takes.
  runningclosed: {
    phase: "running",
    run: building,
    lamp: closedLamp,
    percent: 61.5,
    status: "새 게임 파일 생성 중",
    button: { kind: "pause", enabled: true, primary: false },
  },
  // The patch file is its own file: how far it has come, 40%, is how far the download has.
  downloading: {
    phase: "running",
    run: {
      ...building,
      step: "download",
      done: 515_396_076,
      total: 1_288_490_189,
      activity: "다운로드 중: 00421to00422.patch",
      file: { done: 515_396_076, total: 1_288_490_189 },
    },
    percent: 12,
    status: "패치 파일 다운로드 중",
    button: { kind: "pause", enabled: true, primary: false },
  },
  // The new files are put in place, the usual way: all of them at once, whole. There is no
  // file's figure, and no pause.
  applying: {
    phase: "running",
    run: { ...building, step: "apply", done: 0, total: 0, worked: 0, activity: "반영 중: Map001.wz", file: null },
    percent: 95,
    status: "게임 파일 반영 중",
    button: { kind: "pause", enabled: false, primary: false },
  },
  // The window was closed on the run: the user is asked whether it is to go on.
  closing: {
    phase: "running",
    run: { ...building, asking: true },
    percent: 61.5,
    status: "새 게임 파일 생성 중",
    button: { kind: "pause", enabled: true, primary: false },
  },
  stopping: {
    phase: "stopping",
    run: building,
    percent: 61.5,
    status: "일시 정지 대기",
    busy: true,
    button: { kind: "pause", enabled: false, primary: false },
  },
  paused: {
    phase: "paused",
    run: stopped,
    percent: 61.5,
    status: "일시정지",
    button: { kind: "resume", enabled: true, primary: true },
  },
  failed: {
    phase: "failed",
    run: {
      ...stopped,
      failure: { id: 1, title: "패치에 실패했습니다.", message: "새 게임 파일 검사에 실패했습니다.", details: ["Map001.wz"] },
    },
    percent: 61.5,
    status: "패치 실패",
    statusBad: true,
    button: { kind: "retry", enabled: true, primary: true },
  },
  // The usual way is turned down for room once the game's files have been checked.
  refused: refusedForRoom,
  // The same, where the immediate way has the room the usual way is short of, on a drive that
  // takes it: the dialog says what that way needs and offers it beside 확인, and the button at
  // the bottom right takes it where 다시 시도 stood. While the dialog is open, that button is
  // not lit.
  instead: offering(refusedForRoom, "4.2GB"),
  // The same with the figures of the rehearsal of 1.2.420 to 1.2.421: 4,294 MB needed on a
  // drive with 4,295 MB free. What the way needs is said as no more than what is free.
  insteadtight: offering(refusedWith("4.1GB"), "4.1GB"),
  // The same as `#instead`, where a run of the test world took the turn the moment before the
  // immediate way was taken: the start is turned down for that, and says so.
  insteadbusy: offering(refusedForRoom, "4.2GB"),
  // Twenty of the game's files are not those the patch was made for. The dialog names six and
  // counts the rest; what is copied names all of them.
  mismatch: {
    phase: "failed",
    run: {
      ...stopped,
      step: "verifyInstall",
      activity: "검사 중: String.wz",
      failure: {
        id: 1,
        title: "패치에 실패했습니다.",
        message: "게임 파일이 패치와 일치하지 않습니다.",
        details: [...mismatched.slice(0, 6), `외 ${mismatched.length - 6}개`],
      },
    },
    percent: 39,
    status: "패치 실패",
    statusBad: true,
    button: { kind: "retry", enabled: true, primary: true },
  },
  // The game was started while the new files were being built. The run is turned down before
  // it changes anything.
  gameopened: {
    phase: "failed",
    run: {
      ...stopped,
      activity: "생성 중: Sound.wz",
      failure: { id: 1, title: "메이플스토리를 종료한 후 실행해 주세요.", message: null, details: [] },
    },
    percent: 95,
    status: "패치 불가",
    statusBad: true,
    button: { kind: "retry", enabled: true, primary: true },
  },
  // The server could not be asked which version the folder is at, before the run had come to
  // its first step: the ready screen is back. Of the run there is the dialog, and in the footer
  // what is copied of it, after the dialog as well.
  unreachable: {
    run: {
      ...stopped,
      step: null,
      done: 0,
      total: 0,
      worked: 0,
      activity: "",
      failure: {
        id: 1,
        title: "패치에 실패했습니다.",
        message: "패치 파일을 다운로드할 수 없습니다.",
        details: ["네트워크 연결 상태를 확인해 주세요."],
      },
    },
  },
  done: {
    phase: "done",
    current: "Ver 1.2.422",
    patchAddress: "https://maplestory.dn.nexoncdn.co.kr/Patch/00423/00422to00423.patch",
    run: { ...stopped, activity: "" },
    rows: [folder, space, noPatchFile],
    percent: 100,
    status: "패치 완료",
    summary: "소요 시간 1분 35초 · 변경 파일 718개 · 추가 패치 없음",
    button: { kind: "launch", enabled: true, primary: true },
  },
};
const testFolder: Row = { ...folder, detail: "C:\\Nexon\\MapleT" };
/**
 * The test world beside the live game, installed, with the patch to 1.2.208 on its server.
 * Nothing is said of its server: nothing is known to be in the way.
 */
const testWithPatch: SiteView = {
  ...withPatch,
  server: "test",
  title: "메이플스토리 테스트월드",
  current: "Ver 1.2.207",
  latest: "Ver 1.2.208",
  patchAddress: testPatchAt,
  lamp: null,
  rows: [testFolder, space, { ...patchFile, detail: "01207to01208.patch · 1,229MB" }],
};
/** The test world on a PC that does not have it, which is most: there is no figure and nothing to say of it. */
const testNotInstalled: SiteView = {
  ...testWithPatch,
  ...scripted.notinstalled,
  rows: [
    { ...folder, ok: false, detail: "찾을 수 없음", message: "메이플스토리 테스트월드 설치 경로를 찾을 수 없습니다." },
  ],
};
/** The test world at the seat of the screen `seat`, up to date, in a folder of its own on the shop's drive. */
const testSeated: SiteView = {
  ...testWithPatch,
  current: "Ver 1.2.208",
  latest: "Ver 1.2.208",
  patchAddress: "https://maplestory.dn.nexoncdn.co.kr/PatchT/01209/01208to01209.patch",
  rows: [{ ...testFolder, detail: "G:\\Gamez\\MapleT" }, { ...space, detail: "305.2GB" }, noPatchFile, atSeat],
  percent: 100,
  status: "최신 버전",
  button: { kind: "launch", enabled: true, primary: true },
  diagnosis: { ...seatDiagnosis, report: testSeatReport },
};
/** Screens on which the test world has something to say: what each page says, and whose run is at work. */
const worlds: Record<string, SiteView[]> = {
  // A run is at work for the live game, which keeps the test world's from starting.
  locked: [{ ...withPatch, ...scripted.running }, { ...testWithPatch, locked: "live" }],
  // Nothing proves which version the test world's folder is at: nothing is offered for it.
  unproven: [
    withPatch,
    {
      ...testWithPatch,
      current: null,
      patchAddress: "",
      checkedAt: null,
      rows: [testFolder, space, noPatchFile],
      status: "현재 버전 확인 불가",
      statusBad: true,
      button: { kind: "checkAgain", enabled: true, primary: false },
    },
  ],
  // The test world is closed between two of its operating periods.
  offseason: [
    withPatch,
    {
      ...testWithPatch,
      current: "Ver 1.2.208",
      patchAddress: "https://maplestory.dn.nexoncdn.co.kr/PatchT/01209/01208to01209.patch",
      lamp: { ...openLamp, open: false, season: false },
      rows: [testFolder, space, noPatchFile],
      percent: 100,
      status: "최신 버전",
      button: { kind: "launch", enabled: true, primary: true },
    },
  ],
  // Each client's folder with the last patch this app applied to it, each its own: the live
  // game's, and on the test world's page the test world's.
  recenttest: [
    { ...withPatch, ...scripted.recent },
    { ...testWithPatch, lastPatch: testPatchedHere, lamp: testClosedLamp },
  ],
  // A maintenance of the test world, as its board announces it, with its notice.
  testmaintenance: [withPatch, { ...testWithPatch, lamp: testClosedLamp }],
  // The run of `#failed`, of which the clipboard takes nothing: the button says so.
  copyfailed: [{ ...withPatch, ...scripted.failed }, testNotInstalled],
  // The test world's run failed the immediate way, after it had put new files in place for
  // good: the folder is partly new, and its version is nothing the line can say.
  testfailed: [
    withPatch,
    {
      ...testWithPatch,
      current: null,
      halfPatched: true,
      phase: "failed",
      run: {
        ...stopped,
        activity: "생성 중: Sound000.wz",
        failure: {
          id: 1,
          title: "패치에 실패했습니다.",
          message: "파일 처리 중 오류가 발생했습니다.",
          details: ["오류 5"],
        },
      },
      percent: 70,
      status: "패치 실패",
      statusBad: true,
      button: { kind: "retry", enabled: true, primary: true },
    },
  ],
  // Every line a ready screen can have at once, under the longest the server's line says:
  // a maintenance extended into the next day, and one announced for another day.
  fullextended: [{ ...withPatch, ...scripted.full, lamp: overnightLamp }, testNotInstalled],
  // The same beside the longest lines of the versions: what is counted down stands clear of them.
  recentextended: [{ ...withPatch, ...scripted.recentfull, lamp: overnightLamp }, testNotInstalled],
  fulltomorrow: [{ ...withPatch, ...scripted.full, lamp: tomorrowLamp }, testNotInstalled],
  // Both clients at a seat in a PC room, each with the line that says so: each line opens the
  // page of the PC on its own client's tab, whichever tab was open there last.
  seats: [{ ...withPatch, ...seated }, testSeated],
  // The same, with a run at work for the live game: the test world's line opens the page of
  // the PC all the same.
  seatlocked: [{ ...withPatch, ...seated, ...scripted.running }, { ...testSeated, locked: "live" }],
  // A run was left unfinished in the test world, so its page is the one the app opens on.
  unfinished: [withPatch, { ...testWithPatch, ...scripted.leftover, rows: [testFolder, space, leftover, patchFile] }],
  // The test world is open: its line asks for it to be closed, by its own name, which is the
  // longer of the two.
  testopen: [
    withPatch,
    {
      ...testWithPatch,
      rows: [
        testFolder,
        {
          ...gameOpen,
          label: "메이플스토리 테스트월드를 종료한 후 실행해 주세요.",
          message: "메이플스토리 테스트월드를 종료한 후 실행해 주세요.",
        },
        space,
        { ...patchFile, detail: "01207to01208.patch · 1,229MB" },
      ],
      status: "패치 불가",
      statusBad: true,
      button: { kind: "download", enabled: true, primary: false },
    },
  ],
};
/**
 * What the address asks for: one of the screens above, and after an `@` the page that is
 * open, when that is not the one the app would open on: `#running@settings`, `#patch@test`,
 * `#seat@diagnosis`. `#outdated` is the screen of an app that is too old. The app always has
 * both clients; on the screens of the live game alone, the test world is not installed.
 */
const [asked, askedPage] = window.location.hash.slice(1).split("@");
const browserSites = worlds[asked] ?? [{ ...withPatch, ...scripted[asked] }, testNotInstalled];
const atWork = (site: SiteView) => site.phase === "starting" || site.phase === "running" || site.phase === "stopping";
/**
 * Screens on which not all notifications about patches are chosen: only those that say a run
 * failed, or none. Their clients' pages are those of `#patch`, and the choice is seen in the
 * settings: `#alertfailures@settings`, `#alertoff@settings`.
 */
const patchAlerts: Record<string, PatchAlert> = { alertfailures: "failures", alertoff: "off" };
/**
 * The screen on which the game is started with its launcher. Its clients' pages are those of
 * `#patch`, and the choice is seen in the settings: `#startlauncher@settings`.
 */
const startWays: Record<string, StartWay> = { startlauncher: "launcher" };
export const browserView: AppView = {
  sites: browserSites,
  settings: {
    ...defaultSettings,
    // On the screen that says a drive does not take the immediate way, and on the one of a run
    // that failed that way, that way is chosen.
    immediate: asked === "notntfs" || asked === "testfailed",
    patchAlert: patchAlerts[asked] ?? defaultSettings.patchAlert,
    startWay: startWays[asked] ?? defaultSettings.startWay,
  },
  update: asked === "outdated" ? { latest: "0.2.0", required: true, message: null } : null,
  running: browserSites.find(atWork)?.server ?? null,
};
/** The page a stand-in screen has open, when its address names one. The app opens where it sees fit. */
export const opensOn: ServerId | "settings" | "diagnosis" | null =
  !inApp && (askedPage === "live" || askedPage === "test" || askedPage === "settings" || askedPage === "diagnosis")
    ? askedPage
    : null;
export const browserReport = "Maple Fast Patch 측정 결과";
/**
 * What the backend writes of a run that failed, on the screen that has the run: under its first
 * line, the rows, each with what is said of it from the eighteenth column on, where a letter of
 * Korean takes two; then every file the failure names.
 */
const failureReport = (rows: string[], files: string[] = []) =>
  [
    "Maple Fast Patch 0.1.0 · 2026.11.27 02:24",
    "",
    "[패치 오류]",
    ...rows,
    ...(files.length > 0 ? ["", "[관련 파일]", ...files] : []),
  ].join("\n");
/**
 * What is written of a run of the live game's patch to 1.2.422 that went the usual way and
 * changed nothing: where it failed and why (`failed`), and the files it names.
 */
const liveFailure = (failed: string[], files: string[] = []) =>
  failureReport(
    [
      "서버              본섭",
      ...failed,
      "현재 버전         Ver 1.2.421",
      "대상 버전         Ver 1.2.422",
      "패치 방식         일반 패치",
      "폴더 상태         변경 없음",
    ],
    files,
  );
const failureReports: Record<string, string> = {
  failed: liveFailure(
    ["단계              새 게임 파일 생성", "원인              새 게임 파일 검사에 실패했습니다."],
    ["Map001.wz"],
  ),
  refused: liveFailure(["단계              게임 파일 검사", "원인              디스크 공간이 부족합니다."]),
  instead: liveFailure(["단계              게임 파일 검사", "원인              디스크 공간이 부족합니다."]),
  insteadtight: liveFailure(["단계              게임 파일 검사", "원인              디스크 공간이 부족합니다."]),
  insteadbusy: liveFailure(["단계              게임 파일 검사", "원인              디스크 공간이 부족합니다."]),
  mismatch: liveFailure(
    ["단계              게임 파일 검사", "원인              게임 파일이 패치와 일치하지 않습니다."],
    mismatched,
  ),
  gameopened: liveFailure([
    "단계              새 게임 파일 생성",
    "원인              메이플스토리를 종료한 후 실행해 주세요.",
  ]),
  // The run had come to no step: the screen named none, and neither is one written.
  unreachable: liveFailure(["원인              패치 파일을 다운로드할 수 없습니다."]),
  testfailed: failureReport(
    [
      "서버              테섭",
      "단계              새 게임 파일 생성",
      "원인              파일 처리 중 오류가 발생했습니다.",
      "현재 버전         Ver 1.2.207",
      "대상 버전         Ver 1.2.208",
      "패치 방식         즉시 패치",
      "폴더 상태         일부 반영",
    ],
    ["Sound000.wz"],
  ),
};
/**
 * What the backend writes of the run of a client that failed, on the screen asked for: `null`
 * on `#copyfailed`, where nothing gets to the clipboard.
 */
export const browserFailureReport = (server: ServerId) =>
  browserSites.find((site) => site.server === server)?.run?.failure ? (failureReports[asked] ?? null) : null;
/**
 * How far the check of the game's files is on the screen `#filecheck`. Nothing is read in
 * the browser, so it stays there: 2.1 GB of the 5.8 GB there are to read.
 */
export const browserChecking: Checking | null =
  asked === "filecheck" ? { server: "live", done: 2_254_857_830, total: 6_227_702_579 } : null;
/** What the page is to ask before the game's files are checked, as the backend has it ask. */
export const browserAsksToCheck = "게임 파일을 검사하시겠습니까?\n소요 시간: 약 1분";
/** Whether the settings the browser last had set called for administrator rights. */
let neededRights = false;
/**
 * What the page is to ask once settings are set in the browser. On the screen `#rights` the
 * app runs without administrator rights: once 패치 후 게임 자동 실행 is on and the game is started
 * with its launcher (`needsRights`), whichever was set last, it asks whether the app is to start
 * again with them. Nexon Plug is taken to be there, so with it chosen nothing is asked; the
 * backend asks then too where Nexon Plug could not be used.
 */
export function browserAsks(needsRights: boolean) {
  const nowNeeded = needsRights && !neededRights;
  neededRights = needsRights;
  return asked === "rights" && nowNeeded
    ? "게임 자동 실행에는 관리자 권한이 필요합니다.\n관리자 권한으로 다시 시작하시겠습니까?"
    : null;
}
/** A start in the browser begins nothing. With something in the way it is turned down for that, as in the app. */
export function browserStart(server: ServerId) {
  const rows = browserSites.find((site) => site.server === server)?.rows ?? [];
  const messages = rows.filter((row) => row.ok === false).map((row) => row.message);
  const refusal: Refusal = { kind: "blocked", messages };
  return messages.length > 0 ? Promise.reject<void>(refusal) : Promise.resolve();
}
/**
 * Taking the immediate way in the browser begins nothing either. On the screen `#insteadbusy` a
 * run of the other client has taken the turn, and the start is turned down for that.
 */
export function browserStartImmediate(server: ServerId) {
  if (asked !== "insteadbusy") return browserStart(server);
  const refusal: Refusal = { kind: "busy", messages: ["패치가 진행 중입니다."] };
  return Promise.reject<void>(refusal);
}
/**
 * A start by address in the browser begins nothing either. The address is held against a
 * likeness of the backend's rule, rough and for looking at only: each answer the page can
 * get is there to be seen.
 */
export function browserStartAt(server: ServerId, address: string) {
  const turnedDown = (kind: Refusal["kind"], message: string) => {
    const refusal: Refusal = { kind, messages: [message] };
    return Promise.reject<void>(refusal);
  };
  const parts = /^https?:\/\/([a-z0-9.-]+)(\/[A-Za-z0-9._/-]+\.patch)$/.exec(address.trim());
  if (!parts) return turnedDown("address", "패치 주소가 아닙니다.");
  const [, host, path] = parts;
  if (!/(^|\.)(nexoncdn\.co\.kr|nexon\.com)$/.test(host)) return turnedDown("address", "넥슨 패치 서버 주소가 아닙니다.");
  const own = host === "maplestory.dn.nexoncdn.co.kr" && path.startsWith(server === "live" ? "/Patch/" : "/PatchT/");
  if (!own) {
    const game = browserSites.find((site) => site.server === server)?.title ?? "";
    return turnedDown("ask", `${game} 패치 주소가 아닙니다.\n이 주소로 패치하시겠습니까?`);
  }
  return browserStart(server);
}
// Another address is another screen.
if (!inApp) window.addEventListener("hashchange", () => window.location.reload());
