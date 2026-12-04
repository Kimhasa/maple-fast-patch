import { useEffect, useSyncExternalStore } from "react";
import { closeWindow, minimizeWindow, pageDrawn } from "./api";
import DiagnosisPage from "./DiagnosisPage";
import Icon from "./Icon";
import * as patcher from "./patcher";
import ServerPage from "./ServerPage";
import SettingsPage from "./SettingsPage";
import Sidebar from "./Sidebar";

/** The window's frame: the bar at the top, the sidebar, the page that is open, and a dialog over that page. */
export default function App() {
  const s = useSyncExternalStore(patcher.subscribe, patcher.getState);
  const v = patcher.view(s);
  const { update } = s.app;
  const dialogOpen = s.dialog !== "none";
  /** An address takes room across. Three answers side by side take a little more than a dialog has. */
  const across = s.dialog === "address" ? "wide" : s.dialog === "failed" && v.offer ? "offer" : "";

  useEffect(() => patcher.init(), []);

  /** What the backend first said is on the page: the window, which waits for that, can show. */
  const drawn = s.app.sites.length > 0;
  useEffect(() => {
    if (drawn) void pageDrawn();
  }, [drawn]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") patcher.closeDialog();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <div className="app">
      <header className="top" data-tauri-drag-region>
        <span className="side lead">
          {update && (
            <button className="mini" title={update.message ?? undefined} tabIndex={-1} onClick={patcher.downloadUpdate}>
              새 버전 {update.latest}
            </button>
          )}
        </span>
        <span className="logo" data-tauri-drag-region>
          MAPLE FAST PATCH
        </span>
        <span className="side">
          <button title="최소화" tabIndex={-1} onClick={minimizeWindow}>
            <Icon name="minus" />
          </button>
          <button title="닫기" tabIndex={-1} onClick={closeWindow}>
            <Icon name="x" />
          </button>
        </span>
      </header>

      <div className="frame">
        <Sidebar sites={s.app.sites} running={s.app.running} page={v.page} />
        <div className="content">
          {v.page === "settings" ? (
            <SettingsPage settings={s.app.settings} inert={dialogOpen} />
          ) : v.page === "diagnosis" ? (
            <DiagnosisPage
              sites={s.app.sites}
              tab={s.tab}
              checks={s.checks}
              copied={s.reportCopied}
              inert={dialogOpen}
            />
          ) : (
            v.site && (
              <ServerPage
                key={v.site.server}
                site={v.site}
                v={v}
                settings={s.app.settings}
                copied={s.copied}
                failureCopied={s.failureCopied}
                inert={dialogOpen}
              />
            )
          )}

          {dialogOpen && (
            <div className={`dim ${v.site ? (v.bars ? "run" : "") : "whole"}`}>
              <div className={`dlg ${across}`}>
                <div className="hd">
                  <b>MAPLE FAST PATCH</b>
                  <button title="닫기" onClick={patcher.closeDialog}>
                    <Icon name="x" />
                  </button>
                </div>
                <DialogBody s={s} v={v} />
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

/**
 * A paragraph of a dialog. The size a sentence closes on, as in "(현재 15.8GB).", is kept
 * whole: where the line is too short for it, all of it goes on to the next line.
 */
function Said({ text, className }: { text: string; className?: string }) {
  const parts = text.split(/(\(현재 [^()]*\)\.?)/);
  return (
    <p className={className}>
      {parts.map((part, index) =>
        index % 2 === 1 ? (
          <span key={index} className="whole">
            {part}
          </span>
        ) : (
          part
        ),
      )}
    </p>
  );
}

/** What a dialog says. Its main button takes the keyboard, so Enter answers it. */
function DialogBody({ s, v }: { s: patcher.State; v: ReturnType<typeof patcher.view> }) {
  if (s.dialog === "blocked") {
    return (
      <div className="bd">
        {v.inTheWay.map((message, index) => (
          <Said key={message} text={message} className={index > 0 ? "why" : undefined} />
        ))}
        <button className="primary" onClick={patcher.closeDialog} autoFocus>
          확인
        </button>
      </div>
    );
  }
  if (s.dialog === "address" && s.address) {
    return (
      <div className="bd">
        <label className="field">
          패치 주소
          <input
            value={s.address.value}
            onChange={(event) => patcher.typeAddress(event.target.value)}
            onFocus={(event) => event.target.select()}
            onKeyDown={(event) => {
              // The key answers this dialog and no other: what it would go on to do is left
              // undone, or it would press the button of whatever dialog the answer opens.
              if (event.key !== "Enter") return;
              event.preventDefault();
              patcher.startAtAddress();
            }}
            spellCheck={false}
            autoFocus
          />
        </label>
        <div className="pair">
          <button className="primary" onClick={patcher.startAtAddress}>
            확인
          </button>
          <button className="primary second" onClick={patcher.closeDialog}>
            취소
          </button>
        </div>
      </div>
    );
  }
  if (s.dialog === "closing") {
    return (
      <div className="bd">
        <p>{"패치가 진행 중입니다.\n백그라운드에서 계속 진행하시겠습니까?"}</p>
        <div className="pair">
          <button className="primary" onClick={() => patcher.answerClosing(true)} autoFocus>
            계속 진행
          </button>
          <button className="primary second" onClick={() => patcher.answerClosing(false)}>
            종료
          </button>
        </div>
      </div>
    );
  }
  if (s.dialog === "ask" && s.question) {
    return (
      <div className="bd">
        <p>{s.question.message}</p>
        <div className="pair">
          <button className="primary" onClick={patcher.agree}>
            확인
          </button>
          <button className="primary second" onClick={patcher.closeDialog} autoFocus>
            취소
          </button>
        </div>
      </div>
    );
  }
  if (!s.failure) return null;
  const ok = (
    <button className="primary" onClick={patcher.closeDialog} autoFocus>
      확인
    </button>
  );
  // What is copied of a run that failed is of that run. What has no run behind it has only
  // the one button. A run that went the usual way and was turned down for room has the
  // immediate way beside 확인, where the backend offers it, and a line that says what it
  // needs. 확인 keeps the keyboard: Enter changes nothing.
  const { of } = s.failure;
  const { offer } = v;
  return (
    <div className="bd">
      <p>{s.failure.title}</p>
      {s.failure.message && <Said text={s.failure.message} className="why" />}
      {s.failure.details.map((detail) => (
        <p key={detail} className="why detail">
          {detail}
        </p>
      ))}
      {offer && <p className="why">{offer.line}</p>}
      {of ? (
        <div className="pair">
          <button className="primary second copy" onClick={() => patcher.copyFailure(of.server, of.id)}>
            {patcher.copyFailureWord(s.failureCopied, of.server, of.id)}
          </button>
          {offer && (
            <button
              className="primary second offer"
              title={patcher.immediateWarning}
              disabled={!offer.enabled}
              onClick={() => patcher.startImmediate(offer.server)}
            >
              즉시 패치로 변경
            </button>
          )}
          {ok}
        </div>
      ) : (
        ok
      )}
    </div>
  );
}
