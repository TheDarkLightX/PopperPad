// What the page knows, and how it finds out. Views read `app`, call `act`, and are drawn again by `repaint`.
import { call, listen, Trouble, unlocked } from "./api.js";
import { store } from "./dom.js";
import { setNow } from "./words.js";
import { plip } from "./sound.js";

export const app = {
  home: null,
  trouble: null,
  live: false,
  busy: new Set(),
  notes: [],
  first: false,
  open: new Set(),
  forms: {}, // what somebody has typed or picked, by form
};

const shelf = new Map(); // path -> {value, trouble}
let painter = () => {},
  queued = false;

export const onPaint = (paint) => {
  painter = paint;
};
export function repaint() {
  if (queued) return;
  queued = true;
  requestAnimationFrame(() => {
    queued = false;
    painter();
  });
}

export const go = (path) => {
  location.hash = "#/" + path;
};

/** The last answer for `path`, asked for once. Null while it is on its way. */
export function get(path) {
  if (!shelf.has(path)) {
    shelf.set(path, { value: null, trouble: null });
    void fetchInto(path);
  }
  return shelf.get(path);
}

async function fetchInto(path) {
  try {
    const value = await call(path);
    shelf.set(path, { value, trouble: null });
  } catch (error) {
    note(error);
    shelf.set(path, { value: shelf.get(path)?.value ?? null, trouble: error });
  }
  repaint();
}

/** Ask again for everything on screen that starts with one of `starts`. Old answers stay up until new ones arrive. */
export const refresh = (...starts) =>
  Promise.all([...shelf.keys()].filter((path) => starts.some((start) => path.startsWith(start))).map(fetchInto));
export const forget = (start) => {
  for (const path of [...shelf.keys()]) if (path.startsWith(start)) shelf.delete(path);
};

export async function loadHome() {
  try {
    const home = await call("/api/home");
    setNow(home.now);
    celebrate(app.home, home);
    app.home = home;
    app.trouble = null;
  } catch (error) {
    note(error);
  }
  repaint();
  return app.home;
}

function note(error) {
  if (error instanceof Trouble && (error.code === "gone" || error.status === 401)) app.trouble = error;
}

const still = () =>
  document.documentElement.dataset.motion === "still" || matchMedia("(prefers-reduced-motion: reduce)").matches;
/** One ring on the water around your bird. */
function ripple() {
  if (still()) return;
  for (const [i, ring] of [...document.querySelectorAll(".mine .sc-ring ellipse")].entries()) {
    ring.animate(
      [
        { opacity: 0.9, transform: "scale(.5)" },
        { opacity: 0, transform: "scale(2.3)" },
      ],
      { duration: 1700, delay: i * 320, easing: "ease-out" },
    );
  }
}

/** One drop and one ring for each newly checked piece of work. */
function celebrate(before, home) {
  const last = before ? (before.since?.[0]?.at ?? 0) : Infinity,
    news = home.since?.find((event) => event.at > last);
  if (!news) return;
  plip(news.big);
  setTimeout(ripple, 60);
}

export function say(text) {
  const spot = document.getElementById("polite");
  spot.textContent = "";
  setTimeout(() => {
    spot.textContent = text;
  }, 60); // an empty moment makes a repeated sentence audible
}

let nextNote = 1;
/** A short message at the edge of the page. It stays until read when it asks for something. */
export function toast(text, options = {}) {
  const item = { id: nextNote++, text, ...options };
  app.notes = [...app.notes.filter((old) => old.text !== text), item].slice(-3);
  say(text);
  if (!options.stay) setTimeout(() => drop(item.id), 7000);
  repaint();
}
export const drop = (id) => {
  app.notes = app.notes.filter((item) => item.id !== id);
  repaint();
};

/** Run something the person asked for. Buttons named `key` show that it is under way. Trouble becomes one plain message. */
export async function act(key, work, quiet = false) {
  if (app.busy.has(key)) return null;
  app.busy.add(key);
  app.notes = app.notes.filter((item) => item.from !== key); // a new try, so the last trouble with it is old news
  repaint();
  try {
    return await work();
  } catch (error) {
    if (!(error instanceof Trouble)) throw error;
    note(error);
    if (quiet) throw error;
    if (error.code !== "gone")
      toast(error.message, { tone: "bad", more: error.act, code: error.code, stay: true, from: key });
    return null;
  } finally {
    app.busy.delete(key);
    repaint();
  }
}

export const post = (path, body, patience) => call(path, body, patience);

let line = Promise.resolve(),
  stops = 0;
/**
 * Change what the helper may do. A stop goes out at once and cancels any start that is still waiting. Everything else
 * waits its turn, and no press is lost.
 */
export function helper(change) {
  if ("pause" in change || change.on === false) {
    stops += 1;
    return send(change);
  }
  const before = stops;
  line = line.then(() => (change.on && stops !== before ? null : send(change)));
  return line;
}

let presses = 0;
async function send(change) {
  app.busy.add("helper");
  await act(`helper ${++presses}`, async () => {
    const answer = await post("/api/helper", change);
    if (answer.helper && app.home) app.home.helper = answer.helper;
    await loadHome();
    // Stop has to mean stop. If the work goes on after a pause, switch it off.
    if ("pause" in change && ["working", "waiting"].includes(app.home?.helper.state)) {
      await post("/api/helper", { on: false });
      await loadHome();
    }
  });
  app.busy.delete("helper");
  repaint();
}

let watched = false;
function watch() {
  if (watched) return; // once for this window, however often it is unlocked
  watched = true;
  setInterval(() => {
    if (!app.live && unlocked() && !document.hidden) void fresh();
  }, 5000);
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden && unlocked()) void fresh();
  });
}

/** Keep the page fresh: the live stream if there is one, a question every five seconds if not. */
export async function follow() {
  let wait = 1000;
  watch();
  while (unlocked()) {
    try {
      await listen(heard, () => {
        app.live = true;
        wait = 1000;
      });
    } catch {
      /* fall back to asking */
    }
    app.live = false;
    await new Promise((done) => setTimeout(done, wait));
    wait = Math.min(wait * 2, 30_000);
  }
}

const fresh = () => Promise.all([loadHome(), refresh(...onScreen())]);
let onScreen = () => [];
export const watching = (fn) => {
  onScreen = fn;
};

let due = null;
function heard(message) {
  if (message.type === "home" && message.home) {
    setNow(message.home.now);
    celebrate(app.home, message.home);
    app.home = message.home;
    repaint();
    return;
  }
  if (due) return; // many messages, one refresh
  due = setTimeout(() => {
    due = null;
    void fresh();
  }, 250);
}

export const seen = {
  has: (id) => (store.get("seen") ?? "").split(" ").includes(id),
  add: (id) => {
    store.set("seen", [...(store.get("seen") ?? "").split(" ").filter(Boolean), id].slice(-60).join(" "));
    repaint();
  },
};
