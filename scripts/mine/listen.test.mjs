import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const source = readFileSync(new URL("../../crates/ardia-app/assets/reader/speak.js", import.meta.url), "utf8");

function player() {
  const picked = { chunks: [{ words: [], text: "First." }], from: 0 };
  class AudioContext { resume() {} close() {} }
  class CSSStyleSheet { replaceSync() {} }
  const page = {
    picked, AudioContext, CSSStyleSheet, setInterval: () => 1, clearInterval() {},
    document: { adoptedStyleSheets: [] }, CSS: { highlights: new Map() },
  };
  page.window = page;
  const listen = vm.runInNewContext(source.replace("const collect = (reader) => {", "const collect = (reader) => {\n    return window.picked;"), page);
  listen.draw = () => { listen.host = { remove() {} }; listen.place = {}; };
  return { listen, page };
}

test("Listen closes the player, the menu row starts over with the new selection", () => {
  const { listen, page } = player();
  assert.equal(listen.toggle(null, false).open, true);
  assert.equal(listen.toggle(null, false).open, false);
  listen.toggle(null, true);
  page.picked = { chunks: [{ words: [], text: "Second." }], from: 0 };
  const second = listen.toggle(null, true);
  assert.equal(second.open, true);
  assert.equal(listen.need(second.run).text, "Second.");
});

test("audio made for the earlier text never plays over the new one", async () => {
  const { listen } = player();
  const first = listen.toggle(null, true).run;
  listen.toggle(null, true);
  assert.equal(listen.need(first), null);
  assert.equal(await listen.deliver(first, 0, 1, "AAAA"), false);
});
