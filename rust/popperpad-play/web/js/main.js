// Boot, the frame around every page, and which page is showing.
import { h, morph, store } from "./dom.js";
import { app, drop, follow, go, helper, loadHome, onPaint, repaint, say, watching } from "./app.js";
import { Trouble, unlock, unlocked } from "./api.js";
import { icon, swan } from "./art.js";
import { button, sorry, view } from "./ui.js";
import { many } from "./words.js";
import { first } from "./first.js";
import { home, sentence } from "./home.js";
import { game, problems } from "./problems.js";
import { postProblem } from "./post.js";
import { puzzle } from "./puzzle.js";
import { swaps } from "./swaps.js";
import { library } from "./library.js";
import { you } from "./you.js";

const PLACES = [
  ["home", "Home"],
  ["problems", "Problems"],
  ["swaps", "Swaps"],
  ["library", "Library"],
  ["you", "You"],
];

/** Every page: its place in the menu, its name for the window title, what draws it, and what it shows from the server. */
const PAGES = {
  home: { place: "home", name: "Home", draw: home, uses: ["/api/games", "/api/people"] },
  start: { place: "home", name: "Before your computer helps", draw: first, uses: [] },
  problems: {
    place: "problems",
    name: "Problems",
    draw: (parts) => (parts[0] === "new" ? postProblem() : parts[0] ? game(...parts) : problems()),
    uses: ["/api/games"],
  },
  puzzle: { place: "problems", name: "By hand", draw: (parts) => puzzle(parts[0]), uses: [] },
  swaps: { place: "swaps", name: "Swaps", draw: swaps, uses: ["/api/swaps", "/api/people"] },
  library: { place: "library", name: "Library", draw: library, uses: ["/api/library"] },
  you: { place: "you", name: "You", draw: you, uses: ["/api/you"] },
};

const here = () => {
  let name = "",
    parts = [];
  try {
    [name, ...parts] = location.hash.replace(/^#\/?/, "").split("/").map(decodeURIComponent);
  } catch {
    /* a damaged link leads home */
  }
  return Object.hasOwn(PAGES, name) ? { page: PAGES[name], parts } : { page: PAGES.home, parts: [] };
};

function pauseButton() {
  const it = app.home?.helper;
  if (!it) return null;
  if (it.state === "off") return h("div", { class: "pause" }, h("p", { class: "pause-off" }, "Helping is off"));
  if (it.state === "unable") return h("div", { class: "pause" }, h("p", { class: "pause-off" }, "No jobs here"));
  if (it.state === "paused")
    return h(
      "div",
      { class: "pause" },
      button([icon("play"), "Start again"], () => helper({ on: true }), { kind: "pause-btn" }),
      choices(true),
    );
  return h(
    "div",
    { class: "pause" },
    button(
      [icon("pause"), "Pause"],
      async () => {
        await helper({ pause: 3600 });
        app.menu = true;
        say("Paused for one hour.");
        repaint();
      },
      { kind: "pause-btn" },
    ),
    choices(false),
  );
}

/** The first press stops everything at once. How long is a second, unhurried question. */
function choices(paused) {
  const pick = (pause) => async () => {
    app.menu = false;
    await helper({ pause });
    document.querySelector(".pause-btn")?.focus();
  };
  const morning = () => {
    const d = new Date();
    d.setDate(d.getDate() + 1);
    d.setHours(8, 0, 0, 0);
    return Math.max(3600, Math.round((d - Date.now()) / 1000));
  };
  return [
    h(
      "button",
      {
        type: "button",
        class: "pause-more",
        "aria-expanded": app.menu ? "true" : "false",
        "aria-controls": "pause-menu",
        "aria-label": "How long to pause",
        onclick: () => {
          app.menu = !app.menu;
          repaint();
        },
      },
      icon("down"),
    ),
    h(
      "div",
      { id: "pause-menu", class: "pause-menu", hidden: !app.menu },
      app.menu && [
        h("p", {}, paused ? "Paused. For how long?" : "Pause for how long?"),
        button("One hour", pick(3600), { kind: "menu-item" }),
        button("Until tomorrow at 8", pick(morning()), { kind: "menu-item" }),
        button("Until I say", pick(null), { kind: "menu-item" }),
      ],
    ),
  ];
}

function frame(content, { bare = false } = {}) {
  const { page } = here(),
    current = page.place;
  return h(
    "div",
    { id: "app", class: bare ? "bare" : "" },
    h(
      "a",
      {
        class: "skip",
        href: "#title",
        onclick: (event) => {
          event.preventDefault();
          document.getElementById("title")?.focus();
        },
      },
      "Skip to the page",
    ),
    h(
      "header",
      { class: "top" },
      h(
        "div",
        { class: "top-in" },
        !bare && pauseButton(),
        h("p", { class: "brand" }, swan("black", "brand-swan"), "PopperPad"),
        !bare &&
          h(
            "nav",
            { "aria-label": "Places" },
            h(
              "ul",
              {},
              PLACES.map(([name, label]) =>
                h(
                  "li",
                  {},
                  h(
                    "a",
                    { href: "#/" + name, "aria-current": name === current ? "page" : null },
                    icon(name),
                    h("span", {}, label),
                  ),
                ),
              ),
            ),
          ),
      ),
    ),
    app.trouble?.code === "gone" &&
      h(
        "div",
        { class: "banner", role: "alert" },
        h(
          "p",
          {},
          h("strong", {}, "PopperPad has stopped on this computer."),
          " Nothing is running. Open it again and this page will carry on.",
        ),
      ),
    app.home?.practice &&
      h(
        "div",
        { class: "banner pond" },
        h(
          "p",
          {},
          h("strong", {}, "This is a practice pond."),
          " The birds here are programs on this computer, not people. The work is real, the promises are not. The clock runs faster than yours.",
        ),
      ),
    h("main", { id: "main", key: `${location.hash}|${app.first}` }, content),
    !bare && h("footer", { class: "foot" }, h("p", {}, around()), h("p", {}, "Only this computer can see this page.")),
  );
}

function around() {
  const net = app.home?.net;
  if (!net) return "";
  if (!net.online)
    return net.people
      ? `Nobody else is here right now. You know ${many(net.people, "person", "people")}.`
      : "Nobody else is here yet.";
  return `${many(net.online, "person", "people")} here now, ${many(net.people, "person", "people")} known.`;
}

function locked() {
  const form = (app.forms.code ??= { text: "" });
  const send = (event) => {
    event.preventDefault();
    const letters = form.text.toUpperCase().replace(/[^A-Z0-9]/g, "");
    if (letters.length !== 8) {
      form.wrong = "The code has 8 letters and numbers, like K7QM-4XRD.";
      repaint();
      return;
    }
    void open(letters).catch((error) => {
      form.wrong = error.message;
      form.text = "";
      repaint();
    });
  };
  return frame(
    view({
      title: "This page is locked.",
      full: true,
      scene: { mood: "offline", me: null },
      lead: "Open PopperPad again on this computer, or type the code it printed.",
      kids: h(
        "form",
        { class: "code-form", onsubmit: send, novalidate: true },
        h("label", { for: "code" }, "Code"),
        h(
          "div",
          { class: "row" },
          h("input", {
            id: "code",
            name: "code",
            autocomplete: "one-time-code",
            autocapitalize: "characters",
            spellcheck: "false",
            maxlength: 12,
            placeholder: "K7QM-4XRD",
            "aria-describedby": "code-hint",
            "aria-invalid": form.wrong ? "true" : null,
            oninput: (event) => {
              form.text = event.target.value;
            },
          }),
          h("button", { type: "submit", class: "btn main" }, "Unlock"),
        ),
        h(
          "p",
          { id: "code-hint", class: form.wrong ? "wrong" : "muted", role: form.wrong ? "alert" : null },
          form.wrong ?? "It works once, for 2 minutes.",
        ),
      ),
    }),
    { bare: true },
  );
}

function notes() {
  const spot = document.getElementById("toasts");
  const fresh = h(
    "div",
    { id: "toasts", class: "toasts" },
    app.notes.map((item) =>
      h(
        "div",
        { class: `toast ${item.tone ?? ""}`, key: "n" + item.id },
        icon(item.tone === "bad" ? "warn" : "check"),
        h("div", {}, h("p", {}, item.text), item.more && h("p", { class: "muted" }, item.more)),
        item.label &&
          button(
            item.label,
            () => {
              drop(item.id);
              item.run();
            },
            { kind: "light" },
          ),
        button(icon("cross"), () => drop(item.id), { kind: "close", name: "Close this message" }),
      ),
    ),
  );
  morph(spot, fresh);
}

/** One wrong answer from the server must not leave a dead page. */
function attempt(page, parts) {
  try {
    return page.draw(parts);
  } catch (error) {
    console.error(error);
    return [
      view({ title: page.name }),
      h(
        "div",
        { class: "wide" },
        sorry(new Trouble("We couldn't draw this page. Your work is not affected.", "Load the page again", "draw", 0)),
      ),
    ];
  }
}

const WELCOME = new Set([true, "caught", "missed", "consent"]);
let shown = "",
  spoken = "";

function paint() {
  const root = document.getElementById("app");
  notes();
  if (!unlocked()) {
    morph(root, locked());
    document.title = "Locked · PopperPad";
    return;
  }
  if (!app.home) {
    morph(
      root,
      frame(
        app.trouble
          ? view({
              title: "PopperPad isn't running.",
              lead: "Open it again on this computer. This page will carry on by itself.",
              full: true,
              scene: { mood: "offline", me: null },
            })
          : h("p", { class: "plain muted" }, "Looking at the lake..."),
        { bare: true },
      ),
    );
    return;
  }
  const { page, parts } = here(),
    welcome = WELCOME.has(app.first) || page === PAGES.start;
  const draw = welcome ? PAGES.start : page,
    path = `${location.hash}|${app.first}`,
    arrived = shown !== "" && shown !== path;
  // The main part is keyed by its place, so a new place starts from nothing and an old one is updated in place.
  morph(root, frame(attempt(draw, parts), { bare: welcome }));
  shown = path;
  if (arrived) {
    scrollTo(0, 0);
    document.getElementById("title")?.focus({ preventScroll: true });
  }
  document.title = `${draw.name} · PopperPad`;
  const now = sentence()[0];
  if (spoken && now !== spoken) say(now);
  spoken = now;
}

async function open(ticket) {
  await unlock(ticket);
  await begin();
}

async function begin() {
  const it = await loadHome();
  if (it) app.first = store.get("begun") !== it.me.id && it.me.xp === 0 && ["off", "unable"].includes(it.helper.state);
  app.lastVisit = Number(store.get("visit")) || null;
  store.set("visit", String(Math.floor(Date.now() / 1000)));
  if (!location.hash && store.get("opening") === "problems" && !app.first) go("problems");
  watching(() => here().page.uses);
  repaint();
  void follow();
}

onPaint(paint);
addEventListener("hashchange", () => {
  if (ticketHere()) return;
  app.menu = false;
  app.open.clear();
  if (app.first === "consent" && here().page !== PAGES.start) app.first = false;
  repaint();
});
addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || !app.menu) return;
  app.menu = false;
  repaint();
  document.querySelector(".pause-more")?.focus();
});
document.addEventListener("click", (event) => {
  if (app.menu && !event.target.closest(".pause")) {
    app.menu = false;
    repaint();
  }
});

function ticketHere() {
  const ticket = /^#(?:ticket|t)=([\w.~-]{4,200})$/.exec(location.hash)?.[1];
  if (!ticket) return false;
  history.replaceState(null, "", location.pathname); // used once, then gone from the address bar
  open(ticket).catch((error) => {
    app.forms.code = { text: "", wrong: error.message };
    repaint();
  });
  return true;
}

if (!ticketHere()) {
  if (unlocked()) void begin();
  repaint();
}
