(async () => {
  const wait = (ms) => new Promise((done) => setTimeout(done, ms));
  const video = new URL(location.href).searchParams.get("v");
  const clock = (ms) => {
    const s = Math.floor(ms / 1000), h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60;
    return (h ? h + ":" + String(m).padStart(2, "0") : m) + ":" + String(s % 60).padStart(2, "0");
  };
  const fromCaptions = async () => {
    const asked = () => performance.getEntriesByType("resource").map((e) => e.name)
      .filter((n) => n.includes("/api/timedtext") && new URL(n).searchParams.get("v") === video).pop();
    const button = document.querySelector(".ytp-subtitles-button");
    const was = button?.getAttribute("aria-pressed");
    if (!asked() && button) {
      performance.setResourceTimingBufferSize(performance.getEntriesByType("resource").length + 500);
      if (was === "true") button.click();
      button.click();
      for (let i = 0; i < 24 && !asked(); i++) await wait(250);
    }
    if (button && button.getAttribute("aria-pressed") !== was) button.click();
    if (!asked()) return [];
    const url = new URL(asked());
    url.searchParams.set("fmt", "json3");
    const data = await (await fetch(url, { credentials: "include" })).json();
    return (data.events || []).filter((e) => e.segs)
      .map((e) => [clock(e.tStartMs), e.segs.map((s) => s.utf8).join("")]);
  };
  const lines = await fromCaptions().catch(() => []);
  const title = document.querySelector("ytd-watch-metadata h1")?.textContent.trim() || document.title.replace(/ - YouTube$/, "");
  post("result", JSON.stringify({ title, video, lines }));
})();
