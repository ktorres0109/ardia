import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const source = readFileSync(new URL("../../crates/ardia-engine/src/mine_gestures.js", import.meta.url), "utf8");

function page() {
  const target = new EventTarget();
  const done = [], asks = [];
  class Element { constructor(link) { this.link = link; } closest() { return this.link ? { href: this.link } : null; } }
  const shadow = { append() {}, };
  const node = () => ({ style: {}, append() {}, attachShadow: () => shadow, remove() {}, getRootNode: () => ({ host: { remove() {} } }) });
  const context = {
    Element, setTimeout, clearTimeout, done, innerWidth: 800, scrollY: 0,
    addEventListener: target.addEventListener.bind(target),
    removeEventListener: target.removeEventListener.bind(target),
    document: { createElement: node, documentElement: { append() {} } },
    history: { back: () => done.push("back"), forward: () => done.push("forward"), state: null },
    location: { reload: () => done.push("reload"), href: "https://a.example/x", protocol: "https:" },
  };
  context.window = context;
  context.top = context;
  // Node's own events are never trusted, so the script reads a flag the tests can set.
  const fingers = vm.runInNewContext(source.replaceAll("event.isTrusted", "event.byUser"), context)((kind, json) => {
    const asked = kind === "mineGesture" && JSON.parse(json).do;
    (asked === "pull" ? asks : done).push(asked);
  });
  const fire = (type, x, y, extra = {}) => {
    const event = new Event(type, { cancelable: true });
    Object.assign(event, { button: 0, clientX: x, clientY: y, altKey: false, metaKey: false, ctrlKey: false, shiftKey: false, byUser: true, ...extra });
    Object.defineProperty(event, "target", { value: new Element(extra.link) });
    if ("stamp" in extra) Object.defineProperty(event, "timeStamp", { value: extra.stamp });
    target.dispatchEvent(event);
    return event;
  };
  const drag = (points, extra = { altKey: true }) => {
    const [x0, y0] = points[0];
    fire("mousedown", x0, y0, extra);
    for (const [x, y] of points.slice(1)) fire("mousemove", x, y);
    const [x1, y1] = points.at(-1);
    return fire("mouseup", x1, y1);
  };
  return { done, asks, fingers, drag, fire };
}

test("strokes map to actions", () => {
  const p = page();
  p.drag([[200, 200], [150, 200], [100, 200]]);
  p.drag([[200, 200], [260, 200]]);
  p.drag([[200, 200], [200, 260], [260, 260]]);
  p.drag([[200, 200], [200, 140], [200, 220]]);
  p.drag([[200, 200], [200, 250]]);
  assert.deepEqual(p.done, ["back", "forward", "close", "reload", "newTab"]);
});

test("Shift and a right click on a web link asks for Peek once, with or without the page menu event", () => {
  for (const events of [["mousedown"], ["mousedown", "contextmenu"]]) {
    const p = page();
    const sent = events.map((type) => p.fire(type, 10, 10, { button: 2, shiftKey: true, link: "https://b.example/" }));
    assert.deepEqual(p.done, ["peek"]);
    if (sent[1]) assert.ok(sent[1].defaultPrevented);
  }
  const p = page();
  p.fire("mousedown", 10, 10, { button: 2, link: "https://b.example/" });
  p.fire("mousedown", 10, 10, { button: 2, shiftKey: true, link: "javascript:0" });
  p.fire("mousedown", 10, 10, { button: 2, shiftKey: true });
  assert.deepEqual(p.done, []);
});

test("no Option, a short wiggle or an unknown shape does nothing", () => {
  const p = page();
  p.drag([[200, 200], [100, 200]], {});
  p.drag([[200, 200], [210, 205]]);
  p.drag([[200, 200], [200, 140]]);
  assert.deepEqual(p.done, []);
});

test("a finished gesture eats the mouseup", () => {
  const p = page();
  assert.equal(p.drag([[200, 200], [100, 200]]).defaultPrevented, true);
  assert.equal(p.drag([[200, 200], [205, 200]]).defaultPrevented, false);
});

test("a fresh scroll up at the top, then letting go, reloads", async () => {
  const p = page();
  for (let i = 0; i < 10; i++) p.fire("wheel", 0, 0, { deltaY: -12, deltaX: 0, stamp: 1000 + i * 20 });
  await new Promise((r) => setTimeout(r, 200));
  assert.deepEqual(p.done, ["reload"]);
});

test("a short tug, a mouse notch or scrolling into the top does not reload", async () => {
  const p = page();
  for (let i = 0; i < 3; i++) p.fire("wheel", 0, 0, { deltaY: -20, deltaX: 0, stamp: 1000 + i * 10 });
  await new Promise((r) => setTimeout(r, 200));
  p.fire("wheel", 0, 0, { deltaY: -400, deltaX: 0, stamp: 5000 });
  await new Promise((r) => setTimeout(r, 200));
  p.fire("wheel", 0, 0, { deltaY: 30, deltaX: 0, stamp: 9000 });
  for (let i = 1; i < 12; i++) p.fire("wheel", 0, 0, { deltaY: -30, deltaX: 0, stamp: 9000 + i * 10 });
  await new Promise((r) => setTimeout(r, 200));
  assert.deepEqual(p.done, []);
});

test("pinching in at normal size asks for the tab overview once per pinch", () => {
  const p = page();
  for (let i = 0; i < 8; i++) p.fire("wheel", 0, 0, { ctrlKey: true, deltaY: 12, deltaX: 0, stamp: 1000 + i * 10 });
  for (let i = 0; i < 3; i++) p.fire("wheel", 0, 0, { ctrlKey: true, deltaY: -12, deltaX: 0, stamp: 3000 + i * 10 });
  assert.deepEqual(p.done, ["tabs"]);
});

test("events a page makes up do nothing", () => {
  const p = page();
  p.fire("mousedown", 200, 200, { altKey: true, byUser: false });
  p.fire("mousemove", 200, 260, { byUser: false });
  p.fire("mouseup", 200, 260, { byUser: false });
  assert.deepEqual(p.done, []);
});

test("a flick into the top and its momentum do not reload", async () => {
  const p = page();
  const deltas = [10, 60, 90, 80, 70, 60, 50, 40, 32, 24, 18, 12, 8, 5, 3, 2, 1];
  deltas.forEach((d, i) => p.fire("wheel", 0, 0, { deltaY: -d, deltaX: 0, stamp: 1000 + i * 16 }));
  await new Promise((r) => setTimeout(r, 200));
  assert.deepEqual(p.done, []);
});

test("one bigger momentum event does not turn a flick back into a pull", async () => {
  const p = page();
  const deltas = [10, 60, 90, 80, 70, 60, 50, 40, 32, 24, 55, 20, 12];
  deltas.forEach((d, i) => p.fire("wheel", 0, 0, { deltaY: -d, deltaX: 0, stamp: 1000 + i * 16 }));
  await new Promise((r) => setTimeout(r, 200));
  assert.deepEqual(p.done, []);
});

test("pushing back up before letting go calls the refresh off", async () => {
  const p = page();
  for (let i = 0; i < 10; i++) p.fire("wheel", 0, 0, { deltaY: -12, deltaX: 0, stamp: 1000 + i * 20 });
  for (let i = 10; i < 14; i++) p.fire("wheel", 0, 0, { deltaY: 12, deltaX: 0, stamp: 1000 + i * 20 });
  await new Promise((r) => setTimeout(r, 200));
  assert.deepEqual(p.done, []);
});

test("fingers that rest on a finished pull do not reload until they lift", async () => {
  const p = page();
  for (let i = 0; i < 10; i++) {
    p.fire("wheel", 0, 0, { deltaY: -12, deltaX: 0, stamp: 1000 + i * 20 });
    if (i === 3) p.fingers(true);
  }
  assert.equal(p.asks.length, 1);
  await new Promise((r) => setTimeout(r, 250));
  assert.deepEqual(p.done, []);
  p.fire("wheel", 0, 0, { deltaY: -3, deltaX: 0, stamp: 2000 });
  p.fingers(false);
  assert.deepEqual(p.done, ["reload"]);
  p.fingers(false);
  assert.deepEqual(p.done, ["reload"]);
});

test("lifting after pushing back, or after a short pull, reloads nothing", () => {
  for (const back of [true, false]) {
    const p = page();
    for (let i = 0; i < (back ? 10 : 3); i++) p.fire("wheel", 0, 0, { deltaY: -12, deltaX: 0, stamp: 1000 + i * 20 });
    p.fingers(true);
    if (back) p.fire("wheel", 0, 0, { deltaY: 12, deltaX: 0, stamp: 1300 });
    p.fingers(false);
    assert.deepEqual(p.done, []);
  }
});
