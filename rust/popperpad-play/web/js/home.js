// Home: one sentence, one switch, one next thing.
import { h, store } from "./dom.js";
import { act, app, get, go, helper, loadHome, post, repaint, seen, toast } from "./app.js";
import { icon, swan, who } from "./art.js";
import { bar, button, fold, link, section, view, wave } from "./ui.js";
import { gentle, limitsForm } from "./limits.js";
import { ago, clock, hour, many, now, num, share, since, span, when } from "./words.js";
import { invitation } from "./people.js";
import { keepTime } from "./watch.js";

const HOLDS = {
  cpu_temperature: "Your computer is warm.",
  package_temperature: "Your computer is warm.",
  thermal_state: "Your computer is warm.",
  power: "You're on battery.",
  memory: "Your other programs need the memory.",
  memory_pressure: "Your other programs need the memory.",
  sensor_unavailable: "We can't read this computer's temperature, so we won't run jobs on it.",
  unsupported_platform: "Running jobs isn't ready for this system yet. Everything else works.",
  quiet_hours: "These are your quiet hours.",
};
const open = (game) => ["soon", "open", "closing"].includes(game.state);
const reason = (why) => HOLDS[why] ?? why ?? "";
const forever = (until) => !until || until > Date.now() / 1000 + 5 * 366 * 86_400;

export const trouble = () => app.home.since?.find((event) => event.kind === "trouble" && !seen.has(eventId(event)));
export const triumph = () =>
  app.home.since?.find((event) => event.big && event.kind !== "trouble" && !seen.has(eventId(event)));
export const eventId = (event) => `${event.at}-${(event.ref ?? event.kind).slice(-12)}`;

export function sentence() {
  const { helper: it } = app.home,
    hot = it.sensors?.celsius,
    limit = it.limits.celsius;
  const heat = hot != null && hot > limit && !(it.sensors.on_battery && !it.limits.battery);
  switch (it.state) {
    case "working":
      return ["Your computer is helping.", null];
    case "waiting":
      return ["On, but nothing to do yet.", idling(it)];
    case "paused":
      return [
        forever(it.until) ? "Paused until you say." : `Paused until ${when(it.until)}.`,
        reason(it.why) || "Nothing is taken from you.",
      ];
    case "resting":
      return [
        heat ? `Resting: ${hot} °C. Your limit is ${limit} °C.` : `Resting. ${reason(it.why)}`,
        [
          heat ? "It starts again by itself when it cools." : "It starts again by itself.",
          it.until ? ` Next look at ${clock(it.until)}.` : "",
        ].join(""),
      ];
    case "unable":
      return [
        "This computer can't run jobs. You still can.",
        `${reason(it.why)} You can check and solve by hand.`.trim(),
      ];
    case "offline":
      return ["You're offline.", "Finished work is saved and will go out later. The library and puzzles still work."];
    default:
      return ["Ready when you are.", "Nothing runs until you turn it on."];
  }
}

/** Whether the owner can decide to go on without a sensor. */
export const anyway = () => app.home.helper.cannot?.gently === true;

function theSwitch(it) {
  if (it.state === "unable") return null;
  const on = it.state !== "off" && it.state !== "paused";
  const flip = () =>
    it.state === "paused"
      ? helper({ on: true })
      : it.state === "off"
        ? ((app.first = "consent"), go("start"))
        : helper({ on: false });
  return h(
    "button",
    {
      type: "button",
      role: "switch",
      class: "switch",
      "aria-checked": on ? "true" : "false",
      "aria-label": "Let my computer help",
      "aria-busy": app.busy.has("helper") ? true : null,
      onclick: flip,
    },
    h("span", { class: "switch-track" }, h("span", { class: "switch-knob" })),
    h("span", { class: "switch-word" }, on ? "On" : "Off"),
  );
}

function limitsLine(it) {
  const { cores, max_cores: most, quiet, celsius } = it.limits,
    parts = [gentle(it.limits, it) ? "gently: 1 core, a quarter of the time" : `${cores} of ${many(most, "core")}`];
  if (it.sensors?.celsius != null) parts.push(`${it.sensors.celsius} °C, stops at ${celsius} °C`);
  if (quiet) parts.push(`quiet from ${hour(quiet[0])}`);
  return parts.join(" · ");
}

function hero() {
  const { home } = app,
    it = home.helper,
    change = fold("limits", "Change", () =>
      limitsForm(() => {
        app.open.delete("limits");
        repaint();
      }),
    );
  const [title, lead] = sentence(),
    done = home.job ? share(home.job.done, home.job.total) / 100 : 0;
  return [
    view({
      title,
      lead,
      tall: true,
      scene: {
        fog: it.state === "working" ? 0.75 - 0.6 * done : 0.6,
        swan: Boolean(triumph()),
        hot: it.state === "resting" && (it.sensors?.celsius ?? 0) > it.limits.celsius,
      },
      kids: [
        firstDone(),
        h(
          "div",
          { class: "controls" },
          theSwitch(it),
          h(
            "p",
            { class: "limits" },
            it.state === "unable"
              ? h(
                  "span",
                  { class: "row" },
                  link("Show me a puzzle", "puzzle", { kind: "btn main" }),
                  anyway() &&
                    button(
                      "Help anyway, gently",
                      () => {
                        app.first = "consent";
                        void helper({ limits: { unwatched: true } }).then(() => go("start"));
                      },
                      { kind: "plain", busy: "helper" },
                    ),
                )
              : [limitsLine(it), " ", change.button],
          ),
        ),
      ],
    }),
    h("div", { class: "wide" }, change.body),
  ];
}

function jobRow(job) {
  const done = share(job.done, job.total);
  return section(
    "Now",
    { class: "now" },
    h("p", { class: "job" }, job.what || job.title),
    job.total > 0
      ? h("div", { class: "job-bar" }, bar(job.done, job.total, "This job"), h("span", { class: "figure" }, `${done}%`))
      : h(
          "p",
          {},
          job.done > 0
            ? `${num(job.done)} steps so far. Nobody can say how long this takes, so it looks until the round closes.`
            : "It has just begun.",
        ),
    h(
      "p",
      { class: "muted" },
      job.asked_by && ["Asked by ", who(job.asked_by), ". "],
      job.pay_text && [`It pays ${job.pay_text}. `],
      job.game && job.pay_text && link("Why this much?", `problems/${job.game}/why`),
    ),
  );
}

const GO = {
  puzzle: () => "puzzle",
  game: (card) => `problems/${card.id}`,
  swap: () => "swaps",
  invite: () => "swaps/invite",
  backup: () => "you/words",
  look: () => "puzzle/look",
};

const BY_HAND = {
  kind: "puzzle",
  id: "any",
  title: "Something a computer is bad at",
  text: "A small puzzle that needs a person. Nobody is timing you.",
  action: "Show me",
  minutes: 2,
};

function nextCard(card) {
  if (!card || (card.kind === "backup" && now() < Number(store.get("words-later")))) card = BY_HAND;
  const skip = () => {
    store.set("words-later", String(Math.round(now()) + 36500 * 86400));
    repaint();
  };
  return section(
    "Next for you",
    { class: "next" },
    h(
      "div",
      { class: "note" },
      h("h3", {}, card.title),
      h("p", {}, card.text),
      h(
        "div",
        { class: "row" },
        link(card.action || "Have a look", (GO[card.kind] ?? GO.puzzle)(card), { kind: "btn main" }),
        card.kind !== "puzzle" && link("Give me a puzzle instead", "puzzle"),
        card.minutes && h("span", { class: "muted" }, `About ${many(card.minutes, "minute")}`),
      ),
      card.kind === "backup" && button("I don't mind losing it", skip, { kind: "bare" }),
    ),
  );
}

const LOOKS = {
  find: "find",
  checked: "check",
  paid: "swaps",
  record: "up",
  program: "up",
  broke: "find",
  joined: "you",
  owed: "swaps",
  kept: "library",
  practice: "check",
  trouble: "warn",
};

export const eventRow = (event) =>
  h(
    "li",
    { class: `event ${event.big ? "big" : ""}`, key: eventId(event) },
    LOOKS[event.kind] === "find" ? swan("black", "tiny") : icon(LOOKS[event.kind] ?? "ring"),
    h(
      "span",
      {},
      event.kind === "practice" && h("strong", {}, "Practice: "),
      event.text,
      " ",
      h("span", { class: "muted" }, ago(event.at)),
      event.ref && [
        " ",
        link("Look", event.ref.startsWith("claim:") ? `library/${event.ref.slice(6)}` : `problems/${event.ref}`),
      ],
    ),
  );

function sinceThen(events) {
  if (!events?.length) return null;
  const all = app.open.has("events"),
    rows = all ? events : events.slice(0, 4);
  return section(
    since(app.lastVisit ?? events.at(-1).at),
    { id: "since", class: "since" },
    h("ul", { class: "events" }, rows.map(eventRow)),
    events.length > 4 &&
      button(
        all ? "Show fewer" : `See all ${events.length}`,
        () => {
          all ? app.open.delete("events") : app.open.add("events");
          repaint();
        },
        { kind: "link" },
      ),
  );
}

/** For somebody new: nothing has happened yet, so show where things happen. */
const around = () =>
  section(
    "Or look around",
    {},
    h(
      "ul",
      { class: "around" },
      [
        ["problems", "Problems", "What people are trying to settle right now."],
        ["swaps", "Swaps", "Invite one friend and lend each other computer time."],
        ["library", "Library", "What is known, and how to check it yourself."],
      ].map(([to, name, text]) => h("li", {}, h("h3", {}, link(name, to)), h("p", {}, text))),
    ),
  );

function effort(it) {
  if (!it?.seconds) return null;
  const how = fold("effort", "How we know", () =>
    h(
      "p",
      {},
      `We time the work ourselves. The energy is an estimate: ${num(it.seconds)} seconds of work at the power a core like yours usually draws. Your meter knows better.`,
    ),
  );
  const kwh = it.wh / 1000;
  return h(
    "div",
    { class: "effort" },
    h(
      "p",
      {},
      `${span(it.seconds)} of work, about ${kwh < 0.1 ? kwh.toFixed(3) : kwh.toFixed(1)} kWh of electricity (an estimate). `,
      how.button,
    ),
    how.body,
  );
}

/** The end of the first minute. One status region, so the change from waiting to done is spoken. */
function firstDone() {
  if (!app.first || app.first === "consent" || ["paused", "off"].includes(app.home.helper.state)) return null;
  const event = app.home.since?.find((item) => ["checked", "practice"].includes(item.kind)),
    again = app.checked,
    mine = joined()[0];
  const look = event?.ref ?? (again && `claim:${again.claim.ref}`);
  const later =
    mine &&
    `You're in "${mine.title}". ${mine.next_round ? `Your first patches come when the next round opens, ${soon(mine.next_round)}. ` : ""}Nothing to do until then.`;
  const [title, text] = event
    ? ["First one done.", event.text]
    : again
      ? [
          again.ok ? "First one checked." : "Look at that.",
          [who(again.claim.by), " says: ", h("bdi", {}, again.claim.claim), ". ", again.say],
        ]
      : app.busy.has("begin")
        ? ["Your computer is on.", "It looks for something to check."]
        : ["Your computer is on.", later ?? none()];
  return h(
    "div",
    { class: "note first-done", role: "status" },
    h("h2", {}, title),
    h("p", {}, event?.kind === "practice" && h("strong", {}, "Practice: this one is already settled. "), text),
    !event && again && later && h("p", { class: "muted" }, later),
    h(
      "div",
      { class: "row" },
      look &&
        link("See how it was checked", look.startsWith("claim:") ? `library/${look.slice(6)}` : `problems/${look}`, {
          kind: "btn plain",
        }),
      button(
        "What's next?",
        () => {
          app.first = false;
          repaint();
          document.getElementById("title")?.focus();
        },
        { kind: "main" },
      ),
    ),
  );
}

/** Problems this computer takes part in and that are not over, the one with the next round first. */
const joined = () =>
  (get("/api/games").value?.games ?? [])
    .filter((game) => game.joined && open(game))
    .sort((a, b) => (a.next_round ?? Infinity) - (b.next_round ?? Infinity));

/** "at 12:46", or the day when it isn't today. */
const soon = (seconds) => (/^\d/.test(when(seconds)) ? `at ${when(seconds)}` : when(seconds));

/** Nothing runs right now. Say when that changes, so that waiting does not look like being broken. */
function idling(it) {
  const mine = joined(),
    next = mine.find((game) => game.play === "sweep" && game.next_round)?.next_round;
  if (next) return `You're in ${many(mine.length, "problem")}. New patches are handed out ${soon(next)}.`;
  if (mine.length) return `You're in ${many(mine.length, "problem")}. There is nothing to work on this minute.`;
  if (it.why && !gentle(it.limits, it)) return reason(it.why); // how gently it helps stands beside the switch
  return none();
}

/** Nothing joined. That is only a dead end when there is nothing to join. */
const none = () =>
  get("/api/games").value?.games.some((game) => open(game) && !game.host.me)
    ? ["Your computer takes jobs from the problems you join. You're in none right now. ", link("Pick one", "problems")]
    : "There is no job it can take right now. The puzzles need nobody else.";

/** After a restore or a copy, nothing is written in the owner's name until it is certain what was written before. */
function unsure(say, waits) {
  if (!say) return null;
  const alone = waits && get("/api/people").value?.meeting?.relays.length === 0;
  const sure = () =>
    act("sure", async () => {
      const got = await post("/api/you/sure", {});
      toast(got.say ?? "All right. PopperPad goes on from here.");
      await loadHome();
    });
  return h(
    "div",
    { class: "wide" },
    h(
      "div",
      { class: "note", key: "unsure" },
      h("h2", {}, waits ? "Nothing is written in your name yet" : "Two copies are writing as you"),
      h("p", {}, say),
      waits &&
        h(
          "p",
          { class: "muted" },
          alone
            ? "This goes away by itself once another computer has answered. But this one doesn't know where to meet others yet: add the meeting place you used before, or open a link from a friend."
            : "This goes away by itself once another computer has answered.",
        ),
      h(
        "div",
        { class: "row" },
        alone && link("Find a meeting place", "swaps/invite", { kind: "btn main" }),
        button(waits ? "I have everything, go on" : "This is the one I use", sure, { kind: "plain", busy: "sure" }),
      ),
    ),
  );
}

const PRAISE = {
  broke: "You caught a mistake nobody else had.",
  find: "You settled it.",
  record: "You moved the record.",
  program: "Yours was the best program.",
};
const badly = (text) =>
  /broke a rule/.test(text)
    ? "A host broke a rule."
    : /did not pass/.test(text)
      ? "An answer didn't pass the check."
      : "That job stopped. Nothing was sent.";

function panel() {
  const bad = trouble(),
    good = triumph();
  if (bad) {
    return h(
      "div",
      { class: "wide" },
      h(
        "div",
        { class: "note sorry-note", key: "trouble" },
        icon("warn"),
        h(
          "div",
          {},
          h("h2", {}, badly(bad.text)),
          h("p", {}, bad.text),
          button("All right", () => seen.add(eventId(bad)), { kind: "plain" }),
        ),
      ),
    );
  }
  if (!good) return null;
  return h(
    "div",
    { class: "wide" },
    h(
      "div",
      { class: "find-panel", key: "find" },
      swan("black"),
      h(
        "div",
        {},
        h("h2", {}, PRAISE[good.kind] ?? "That was you."),
        h("p", {}, good.text),
        h(
          "div",
          { class: "row" },
          good.ref &&
            link(
              { record: "See the answer", program: "See the program" }[good.kind] ?? "See the case",
              good.ref.startsWith("claim:") ? `library/${good.ref.slice(6)}` : `problems/${good.ref}`,
              { kind: "btn plain light" },
            ),
          button("Lovely", () => seen.add(eventId(good)), { kind: "light bare" }),
        ),
      ),
    ),
  );
}

export function home() {
  const { home: it } = app,
    idle = ["off", "unable", "offline"].includes(it.helper.state) || !it.job;
  const next = nextCard(it.next);
  const asked = get("/api/games").value?.games?.find((game) => game.watch === false && open(game));
  return [
    hero(),
    unsure(it.unsure, it.unsure_waits),
    it.clock_say &&
      h(
        "div",
        { class: "wide" },
        h("div", { class: "note", key: "clock" }, h("h2", {}, "Please check the clock"), h("p", {}, it.clock_say)),
      ),
    panel(),
    asked && h("div", { class: "wide" }, keepTime(asked, { named: true })),
    h(
      "div",
      { class: `spread ${idle ? "idle" : ""}` },
      idle
        ? [next, sinceThen(it.since) ?? around()]
        : [h("div", {}, jobRow(it.job), wave(), sinceThen(it.since)), next],
    ),
    h("div", { class: "wide" }, effort(it.effort), !it.net?.people && invitation()),
  ];
}
