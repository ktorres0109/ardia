(function (post) {
  if (window !== window.top || !/^(https?|file):$/.test(location.protocol)) return;
  const { stringify } = JSON;
  const tell = (what, link) => post("mineGesture", stringify({ do: what, link }));
  const STEP = 30;
  const ARROWS = { L: "←", R: "→", U: "↑", D: "↓" };
  const ACTIONS = {
    L: ["Back", () => history.back()],
    R: ["Forward", () => history.forward()],
    D: ["New Tab", () => tell("newTab")],
    DR: ["Close Tab", () => tell("close")],
    UD: ["Reload", () => location.reload()],
  };
  let last = null, strokes = "", moved = false, pill = null;

  const skips = (target) =>
    !(target instanceof Element) ||
    !!target.closest('input, textarea, select, canvas, [contenteditable=""], [contenteditable="true"], [draggable="true"]');
  const direction = (dx, dy) => (Math.abs(dx) > Math.abs(dy) ? (dx > 0 ? "R" : "L") : dy > 0 ? "D" : "U");

  function show(text, x, y) {
    if (!pill) {
      const host = document.createElement("ardia-gesture");
      const root = host.attachShadow({ mode: "closed" });
      pill = document.createElement("div");
      pill.style.cssText = "position:fixed;z-index:2147483647;pointer-events:none;padding:6px 12px;border-radius:999px;" +
        "background:rgba(20,20,22,.88);color:#fff;font:600 13px -apple-system,system-ui,sans-serif;" +
        "box-shadow:0 4px 16px rgba(0,0,0,.3);transform:translate(-50%,-140%)";
      root.append(pill);
      document.documentElement.append(host);
    }
    pill.textContent = text;
    pill.style.left = x + "px";
    pill.style.top = y + "px";
  }
  function hide() {
    pill?.getRootNode().host.remove();
    pill = null;
  }
  function swallowNextClick() {
    const stop = (event) => {
      event.preventDefault();
      event.stopImmediatePropagation();
    };
    addEventListener("click", stop, { capture: true, once: true });
    setTimeout(() => removeEventListener("click", stop, true), 0);
  }

  addEventListener("mousedown", (event) => {
    if (!event.isTrusted) return;
    if (event.button !== 0 || !event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
    if (skips(event.target)) return;
    last = { x: event.clientX, y: event.clientY };
    strokes = "";
    moved = false;
    event.preventDefault();
  }, true);

  addEventListener("mousemove", (event) => {
    if (!event.isTrusted) return;
    if (!last) return;
    const dx = event.clientX - last.x, dy = event.clientY - last.y;
    if (Math.hypot(dx, dy) < STEP) return;
    const d = direction(dx, dy);
    if (!strokes.endsWith(d)) strokes += d;
    last = { x: event.clientX, y: event.clientY };
    moved = true;
    const known = ACTIONS[strokes];
    show(known ? known[0] : [...strokes].map((s) => ARROWS[s]).join(" "), event.clientX, event.clientY);
  }, true);

  addEventListener("mouseup", (event) => {
    if (!event.isTrusted) return;
    if (!last || event.button !== 0) return;
    last = null;
    hide();
    if (!moved) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    swallowNextClick();
    ACTIONS[strokes]?.[1]();
  }, true);
  const PULL = 90, IDLE = 300, LET_GO = 160, MIN_EVENTS = 5, MIN_HELD = 150, MOMENTUM_DROPS = 4, REARM_RISES = 3;
  let pull = null, lastWheel = -Infinity, spinner = null;
  const atTop = (target) => {
    for (let n = target instanceof Element ? target : null; n; n = n.parentElement) if (n.scrollTop > 0) return false;
    return (window.scrollY || 0) <= 0;
  };
  function ring(progress) {
    if (!spinner) {
      const host = document.createElement("ardia-pull");
      const root = host.attachShadow({ mode: "closed" });
      const disc = document.createElement("div");
      disc.style.cssText = "position:fixed;top:0;left:50%;z-index:2147483647;pointer-events:none;width:36px;height:36px;" +
        "margin-left:-18px;border-radius:50%;display:grid;place-items:center;background:#fff;box-shadow:0 2px 12px rgba(0,0,0,.35)";
      const arc = document.createElement("div");
      arc.style.cssText = "width:20px;height:20px;border-radius:50%;" +
        "-webkit-mask:radial-gradient(farthest-side,transparent calc(100% - 3px),#000 0)";
      disc.append(arc);
      root.append(disc);
      document.documentElement.append(host);
      spinner = { host, disc, arc };
    }
    const color = progress >= 1 ? "#0a84ff" : "#8e8e93";
    spinner.arc.style.background = "conic-gradient(" + color + " " + Math.round(progress * 300) + "deg,transparent 0)";
    spinner.arc.style.transform = "rotate(" + Math.round(progress * 180) + "deg)";
    spinner.disc.style.transform = "translateY(" + Math.round(progress * 56 - 40) + "px)";
    spinner.disc.style.opacity = String(Math.min(1, progress * 2));
  }
  function dropRing() {
    const gone = spinner;
    spinner = null;
    if (!gone) return;
    if (!gone.disc.animate || matchMedia("(prefers-reduced-motion: reduce)").matches) return gone.host.remove();
    gone.disc.animate([{ opacity: gone.disc.style.opacity }, { opacity: 0 }], { duration: 160, easing: "ease-out" })
      .onfinish = () => gone.host.remove();
  }
  const ready = () =>
    pull.sum >= PULL && pull.events >= MIN_EVENTS && pull.held >= MIN_HELD && !pull.event?.defaultPrevented;
  const letGo = () => {
    if (!pull || !pull.ok) return;
    pull.ok = false;
    clearTimeout(pull.timer);
    if (!ready()) return dropRing();
    ring(1);
    spinner.arc.animate?.([{ transform: "rotate(0deg)" }, { transform: "rotate(360deg)" }], { duration: 700, iterations: Infinity });
    setTimeout(dropRing, 4000);
    location.reload();
  };
  addEventListener("wheel", (event) => {
    if (!event.isTrusted) return;
    if (event.ctrlKey || event.metaKey || Math.abs(event.deltaX) > Math.abs(event.deltaY) || last) return;
    const now = event.timeStamp;
    const fresh = now - lastWheel > IDLE && !(pull?.ok && pull.down);
    lastWheel = now;
    if (fresh) pull = { sum: 0, events: 0, held: 0, from: now, size: 0, drops: 0, rises: 0, coasting: false, down: false, asked: false, ok: event.deltaY < 0 && atTop(event.target), timer: 0 };
    if (!pull || !pull.ok) return;
    if (event.deltaY > 0) {
      if (event.deltaY <= 2) return;
      pull.ok = false;
      clearTimeout(pull.timer);
      return dropRing();
    }
    if (pull.event?.defaultPrevented) {
      pull.ok = false;
      return dropRing();
    }
    pull.event = event;
    const size = -event.deltaY;
    if (size > pull.size) { pull.drops = 0; pull.rises += 1; }
    else if (size < pull.size) { pull.drops += 1; pull.rises = 0; }
    pull.size = size;
    if (pull.drops >= MOMENTUM_DROPS) pull.coasting = true;
    else if (pull.rises >= REARM_RISES) pull.coasting = false;
    if (!pull.coasting) {
      pull.sum += size;
      pull.events += 1;
      pull.held = now - pull.from;
    }
    if (pull.sum > 16) ring(Math.min(1, pull.sum / PULL) * (ready() ? 1 : 0.95));
    if (pull.sum > 16 && !pull.asked) {
      pull.asked = true;
      tell("pull");
    }
    clearTimeout(pull.timer);
    if (!pull.down) pull.timer = setTimeout(letGo, LET_GO);
  }, { capture: true, passive: true });
  const PINCH = 60;
  let pinch = { sum: 0, at: -Infinity, fired: false };
  addEventListener("wheel", (event) => {
    if (!event.isTrusted) return;
    if (!event.ctrlKey || event.deltaY <= 0) return;
    if ((window.visualViewport?.scale || 1) > 1.01) return;
    const now = event.timeStamp;
    if (now - pinch.at > IDLE) pinch = { sum: 0, at: now, fired: false };
    pinch.at = now;
    pinch.sum += event.deltaY;
    if (pinch.fired || pinch.sum < PINCH) return;
    pinch.fired = true;
    tell("tabs");
  }, { capture: true, passive: true });
  const shiftedLink = (event) => {
    if (!event.isTrusted || !event.shiftKey || event.button !== 2 || !(event.target instanceof Element)) return null;
    const link = event.target.closest("a[href]");
    return link && /^https?:/.test(link.href) ? link.href : null;
  };
  addEventListener("mousedown", (event) => {
    const link = shiftedLink(event);
    if (link) tell("peek", link);
  }, true);
  addEventListener("contextmenu", (event) => {
    if (!shiftedLink(event)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
  }, true);

  addEventListener("blur", () => {
    last = null;
    hide();
    dropRing();
  });

  return (down) => {
    if (!pull?.ok) return;
    pull.down = down;
    clearTimeout(pull.timer);
    if (!down) letGo();
  };
})