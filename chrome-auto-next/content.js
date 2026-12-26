// 影片播完自動換下一部。每個網站只差在：哪些頁面算、怎麼按「下一部」、怎麼看出使用者正在忙。
(() => {
  "use strict";
  const TICK = 250;           // 多久看一次影片播到哪
  const TAIL = 0.4;           // 剩這麼多秒就換；短影片預設會自己重播，等到最後就錯過了
  const WAIT = 1500;          // 按了下一部，等多久還沒換就改用下一種方法

  const click = (...list) => () => {
    for (const s of list) {
      const e = document.querySelector(s);
      if (e && !e.disabled && e.getAttribute("aria-disabled") !== "true") {
        e.click();
        return true;
      }
    }
    return false;
  };
  const key = (name, code) => () => {
    const o = { key: name, code: name, keyCode: code, which: code, bubbles: true, cancelable: true, composed: true };
    document.body.dispatchEvent(new KeyboardEvent("keydown", o));
    document.body.dispatchEvent(new KeyboardEvent("keyup", o));
    return true;
  };
  const down = key("ArrowDown", 40);
  const seen = (s) => [...document.querySelectorAll(s)].some((e) => e.getClientRects().length > 0);

  const SITES = {
    "www.youtube.com": {
      here: () => location.pathname.startsWith("/shorts/"),
      next: [
        click("#navigation-button-down button", "#navigation-button-down yt-icon-button"),
        down,
        () => {
          const c = document.querySelector("#shorts-container");
          if (c) c.scrollBy({ top: c.clientHeight, behavior: "smooth" });
          return !!c;
        },
      ],
      busy: () => seen('ytd-shorts ytd-engagement-panel-section-list-renderer[visibility="ENGAGEMENT_PANEL_VISIBILITY_EXPANDED"]'),
    },
    "www.douyin.com": {
      here: () => true,
      next: [click('[data-e2e="video-switch-next-arrow"]'), down],
      busy: () => seen('[data-e2e="comment-list"]'),
    },
    "www.tiktok.com": {
      here: () => true,
      next: [click('[data-e2e="arrow-right"]', 'button[aria-label="Go to next video"]'), down],
      busy: () => seen('[class*="DivCommentListContainer"]'),
    },
    // 一般長影片：真的播完才換，不提早；它自己的「自動連播」有開就會先換
    "www.bilibili.com": {
      here: () => /^\/([\w-]+\/)?(video|bangumi\/play)\//.test(location.pathname),
      whole: true,
      next: [click(".bpx-player-ctrl-next"), click(".next-play a[href*='/video/']", ".video-page-card-small a[href*='/video/']", ".card-box a[href*='/video/']")],
      busy: () => false,
    },
  };
  const site = SITES[location.hostname];
  if (!site) return;

  let on = true;
  let last = { id: "", t: 0 };
  let touched = 0;            // 使用者最近一次碰畫面；拖進度條不能當成重播
  let job = null;             // 正在換：{ id, step, at }
  let played = "";            // 看過它在播的那一部；剛換頁時舊影片還停在結尾，不能算播完
  let given = "";             // 這一部試過都換不了，不要一直試

  // 目前在看的影片：露出面積最大的那一個
  const current = () => {
    let best = null, most = 0;
    for (const v of document.querySelectorAll("video")) {
      const r = v.getBoundingClientRect();
      const w = Math.min(r.right, innerWidth) - Math.max(r.left, 0), h = Math.min(r.bottom, innerHeight) - Math.max(r.top, 0);
      const area = w > 0 && h > 0 ? w * h : 0;
      if (area > most) [best, most] = [v, area];
    }
    return best;
  };
  const idOf = (v) => location.pathname + location.search + "|" + (v.currentSrc || v.src) + "|" + Math.round(v.duration * 10);

  const typing = () => {
    const e = document.activeElement;
    return !!e && (e.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(e.tagName));
  };

  function over(v, id) {
    const d = v.duration;
    if (!Number.isFinite(d) || d < 1) return false;       // 直播沒有長度
    if (v.ended) return true;
    if (site.whole || v.paused) return false;
    const pace = Math.max(1, v.playbackRate || 1);
    if (d - v.currentTime < TAIL * pace) return true;
    // 分頁在背景時檢查得比較慢，可能已經從頭重播了
    return last.id === id && last.t > d - 2 * pace && last.t - v.currentTime > d / 2 && Date.now() - touched > 1500;
  }

  function tick() {
    if (!on || !site.here()) {
      job = null;
      show();
      return;
    }
    show();
    const v = current();
    if (!v) return;
    const id = idOf(v), now = Date.now();
    if (job) {
      if (id !== job.id) {
        job = null;
        last = { id, t: v.currentTime };
      } else if (now - job.at > WAIT) press();
      return;
    }
    const end = over(v, id);
    if (!end && !v.paused) played = id;
    if (id !== given && id === played && end && !typing() && !site.busy()) {
      // B 站自己的自動連播有開就讓它先換
      job = { id, step: 0, at: now };
      if (!site.whole) press();
    } else last = { id, t: v.currentTime };
  }

  function press() {
    while (job.step < site.next.length) {
      job.at = Date.now();
      if (site.next[job.step++]()) return;
    }
    given = job.id;
    job = null;
    say("沒有下一部了");
  }

  // ---------- 畫面上的按鈕：放在 shadow DOM，不受網站樣式影響 ----------
  const host = document.createElement("div");
  host.id = "auto-next-host";
  const root = host.attachShadow({ mode: "open" });
  root.innerHTML = `
    <style>
      button {
        position: fixed; left: 12px; top: 50%; transform: translateY(-50%); z-index: 2147483647;
        display: flex; align-items: center; gap: 10px; min-height: 56px; padding: 0 16px;
        border: 0; border-radius: 14px; background: #232932; color: #ecf0f5; cursor: pointer;
        font: 600 16px/1.25 "Microsoft JhengHei UI", system-ui, sans-serif; text-align: left;
        transition: opacity .2s ease-out; touch-action: manipulation;
      }
      button.quiet { opacity: .4; }
      button:hover, button:focus-visible { opacity: 1; }
      button:focus-visible { outline: 3px solid #4fb3ff; outline-offset: 2px; }
      i { position: relative; flex: none; width: 44px; height: 24px; border-radius: 12px; background: #4a5565; }
      i::after { content: ""; position: absolute; left: 3px; top: 3px; width: 18px; height: 18px; border-radius: 50%; background: #ecf0f5; }
      [aria-pressed="true"] i { background: #58d68d; }
      [aria-pressed="true"] i::after { left: 23px; background: #0b0d10; }
      /* 直立時影片佔滿整個寬度，變淡後只留開關，不擋字 */
      @media (max-width: 700px) { button { top: 128px; left: 4px; transform: none; padding: 0 8px; } button.quiet span { display: none; } }
      @media (prefers-reduced-motion: reduce) { button { transition: none; } }
      [hidden] { display: none; }
    </style>
    <button type="button" hidden><i></i><span></span></button>`;
  const btn = root.querySelector("button"), label = root.querySelector("span");
  let note = "", noteUntil = 0, loud = Date.now() + 4000;

  function show() {
    const now = Date.now();
    btn.hidden = !site.here();
    btn.setAttribute("aria-pressed", String(on));
    const text = now < noteUntil ? note : `自動下一部：${on ? "開" : "關"}`;
    if (label.textContent !== text) label.textContent = text;
    btn.classList.toggle("quiet", now > loud);
    if (!host.isConnected) document.documentElement.append(host);
  }
  function say(text) {
    note = text;
    noteUntil = loud = Date.now() + 4000;
    show();
  }

  btn.addEventListener("click", () => {
    on = !on;
    given = "";
    job = null;
    loud = Date.now() + 4000;
    chrome.storage.local.set({ on });
    btn.blur();
    show();
  });
  addEventListener("pointerdown", () => { touched = Date.now(); }, true);
  chrome.storage.onChanged.addListener((c) => {
    if (c.on) on = c.on.newValue !== false;
  });
  chrome.storage.local.get({ on: true }).then((s) => {
    on = s.on !== false;
    setInterval(tick, TICK);
  });
})();
