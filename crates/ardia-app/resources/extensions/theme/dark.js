// Runs Dark Reader's dynamic engine (darkreader.js, loaded just before this file) in every frame.
// The background decides the mode; this asks for it, enables or disables, and leaves already-dark pages alone.
(() => {
  DarkReader.setFetchMethod(async (url) => {
    // Cross-origin stylesheets and images: the background fetch has host permissions and no CORS limit.
    const r = await ztSend({ type: "fetch", url });
    if (!r) throw new Error("Zen Theme could not fetch " + url);
    const bytes = Uint8Array.from(atob(r.body), (c) => c.charCodeAt(0)); // sent as base64, see background.js
    return new Response(bytes, { headers: { "content-type": r.type } });
  });
  const lum = (c) => {
    const m = c.match(/[\d.]+/g);
    if (!m || (m.length > 3 && +m[3] === 0)) return null;
    const [r, g, b] = m.slice(0, 3).map((v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  // The page's own colors: Dark Reader's sheets are switched off and back on in one task, so nothing paints in between.
  function bare(read) {
    const own = [...document.querySelectorAll("style.darkreader")].map((s) => s.sheet).filter((s) => s && !s.disabled);
    own.forEach((s) => (s.disabled = true));
    try { return read(); } finally { own.forEach((s) => (s.disabled = false)); }
  }
  function pageIsDark() {
    return bare(() => {
      const body = document.body || document.documentElement, cs = getComputedStyle(body);
      const bg = lum(cs.backgroundColor) ?? lum(getComputedStyle(document.documentElement).backgroundColor);
      // No painted background: the canvas follows color-scheme, so light text means the page is already dark.
      return bg !== null ? bg < 0.2 : lum(cs.color) > 0.5;
    });
  }
  // A phone can't read a recolored QR code, so codes keep the site's colors on a white card.
  const named = (e) => /(^|[^a-z])qr/i.test([e.id, e.getAttribute("class"), e.getAttribute("alt"), e.getAttribute("aria-label"), e.parentElement?.id, e.parentElement?.getAttribute("class")].join(" "));
  const drawn = (svg) => !svg.querySelector("text, line, polyline") && (svg.querySelectorAll("rect, circle, path, polygon, use").length >= 150
    || [...svg.querySelectorAll("path")].some((p) => { const d = p.getAttribute("d") || ""; return d.length > 1500 && !/[acqst]/i.test(d); }));
  const square = (e) => { const r = e.getBoundingClientRect(); return r.width >= 80 && r.width <= 700 && Math.abs(r.width - r.height) <= r.width * 0.03; };
  let codes = new Map(), codeObs = null, codeTimer = 0;
  const put = (e, name, value) => {
    const was = [e, name, e.style.getPropertyValue(name), e.style.getPropertyPriority(name)];
    e.style.setProperty(name, value, "important");
    return was;
  };
  const undo = (list) => list.forEach(([e, name, value, priority]) => (value ? e.style.setProperty(name, value, priority) : e.style.removeProperty(name)));
  function keepCodes() {
    codeTimer = 0;
    if (!on) return;
    for (const e of codes.keys()) if (!e.isConnected) codes.delete(e);
    for (const e of document.querySelectorAll("svg, canvas, img")) {
      const svg = e.localName === "svg", mark = svg ? e.querySelector(":scope > :last-child, :scope > g > :last-child") : e;
      const old = codes.get(e);
      if (old && old.mark === mark && old.count === e.childElementCount) continue;
      if (!(svg ? drawn(e) : named(e)) || !square(e)) continue;
      if (old) undo(old.was);
      const all = svg ? [e, ...e.querySelectorAll("g, rect, circle, path, polygon, use")] : [];
      const real = bare(() => all.map((x) => getComputedStyle(x).fill)), was = all.map((x, i) => put(x, "fill", real[i]));
      const dark = real.filter((c) => (lum(c) ?? 1) < 0.4).length * 4 > real.length;
      if (!svg || dark) was.push(put(e, "background-color", "#fff"), put(e, "outline", "12px solid #fff"));
      codes.set(e, { mark, count: e.childElementCount, was });
    }
  }
  function watchCodes() {
    if (!on) { codeObs?.disconnect(); codeObs = null; for (const c of codes.values()) undo(c.was); codes.clear(); return; }
    if (codeObs || !document.documentElement) return;
    const soon = () => { codeTimer ||= setTimeout(keepCodes, 400); };
    codeObs = new MutationObserver(soon);
    codeObs.observe(document.documentElement, { childList: true, subtree: true });
    soon();
  }
  let on = false, detect = false;
  function check() {
    if (!on || !detect || !document.body || !pageIsDark()) return;
    DarkReader.disable(); on = false; watchCodes();
    if (window === top) ztSend({ type: "pageDark" }).catch(() => {});
  }
  // Site's own dark theme behind a body class (NATIVE_DARK in background.js): add it, and put it back if the app's
  // own startup code removes it (WaitWell re-applies its saved light/dark setting after login).
  let keep = null, keepObs = null;
  function bodyClass(cls) {
    keep = cls || null;
    if (keepObs) { keepObs.disconnect(); keepObs = null; }
    if (!keep) return;
    const put = () => { if (document.body && !document.body.classList.contains(keep)) document.body.classList.add(keep); };
    const watch = () => { put(); keepObs = new MutationObserver(put); keepObs.observe(document.body, { attributes: true, attributeFilter: ["class"] }); };
    if (document.body) watch(); else document.addEventListener("DOMContentLoaded", watch, { once: true });
  }
  async function refresh() {
    const c = await ztSend({ type: "config", url: location.href }).catch(() => null);
    const cls = c && c.bodyClass;
    if (keep && keep !== cls && document.body) document.body.classList.remove(keep);
    bodyClass(cls);
    if (!c || !c.dynamic) { if (on) DarkReader.disable(); on = false; watchCodes(); return; }
    detect = c.detect && window === top; // only the top page decides; a frame's own body color misleads (ServiceNow dashboards)
    DarkReader.enable(c.theme, c.fix); on = true; watchCodes();
    if (document.readyState !== "loading") check();
  }
  document.addEventListener("DOMContentLoaded", check);
  window.addEventListener("load", () => { check(); if (on) keepCodes(); }); // some sites switch to their dark theme from script, after DOMContentLoaded
  browser.runtime.onMessage.addListener((m) => { if (m.type === "zt-refresh") refresh(); });
  refresh();
})();
