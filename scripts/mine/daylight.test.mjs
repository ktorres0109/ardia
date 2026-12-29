import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../crates/ardia-app/resources/extensions/theme/background.js", import.meta.url), "utf8");
const isDay = new Function(`return ${source.match(/const isDay = (.*);\n/)[1]}`)();

test("websites are light from 10:00 to 19:00", () => {
  const at = (h, m) => isDay(new Date(2026, 0, 1, h, m));
  assert.deepEqual([at(9, 59), at(10, 0), at(18, 59), at(19, 0)], [false, true, true, false]);
});

test("only a choice other than Auto keeps its look by day", () => {
  const chosen = new Function(`return ${source.match(/const chosen = (.*);\n/)[1]}`)();
  const c = { sites: { "a.com": "dark", "sheets.google.com": "auto", "b.com": "off" } };
  assert.deepEqual(["x.a.com", "sheets.google.com", "b.com", "c.com"].map((h) => chosen(c, h)), [true, false, true, false]);
});

test("the theme shortcut always changes what is on screen", () => {
  const part = (name) => source.match(new RegExp(`const ${name} = .*;\n`))[0];
  const flipped = new Function(`${part("SITE_DEFAULTS")}${part("siteMode")}${part("chosen")}${part("flipped")}return flipped;`)();
  const c = { sites: { "dark.com": "dark", "off.com": "off" } };
  assert.deepEqual(["new.com", "dark.com", "off.com"].map((h) => flipped(c, h, true)), ["dark", "auto", "dark"]);
  assert.deepEqual(["new.com", "dark.com", "off.com"].map((h) => flipped(c, h, false)), ["off", "off", "auto"]);
});

test("the dark Wikipedia style flips the pictures Wikipedia marks for the dark", (t) => {
  const styles = JSON.parse(readFileSync(new URL("../../crates/ardia-app/resources/extensions/theme/styles.json", import.meta.url), "utf8"));
  if (!styles.length) return t.skip("the published copy ships no styles");
  const css = styles.find((s) => s.c.includes("figure.skin-invert img")).c;
  assert.match(css, /clientpref-day \.mw-parser-output :where\(figure\.skin-invert img,[^}]*filter: invert\(1\)/);
});
