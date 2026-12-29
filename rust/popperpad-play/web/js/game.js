// One problem: what is claimed, how it stands, how to take part, what it pays and why.
import { h } from "./dom.js";
import { act, app, get, post, refresh, repaint, say } from "./app.js";
import { icon, swan, who } from "./art.js";
import { keepTime } from "./watch.js";
import { agent } from "./agent.js";
import { formOf, sent } from "./answers.js";
import { language } from "./language.js";
import { button, link, quiet, ready, section, view, wave } from "./ui.js";
import { lakeMap } from "./lakemap.js";
import { recordLine, roundClock, single } from "./charts.js";
import { picture } from "./picture.js";
import { kindLine, roundsIn, timing } from "./problems.js";
import { ago, clock, many, num, PHASE, PLAY, roughly, when } from "./words.js";

const path = (ref) => `/api/games/${encodeURIComponent(ref)}`;
const form = (ref) =>
  (app.forms["game " + ref] ??= { shards: 4, text: "", side: "counter", checks: 5, winners: 1, all: false });

let again = null;
/** A problem that was just posted, or that a friend just spoke of, may take a moment to get here. */
function onItsWay(ref) {
  const { value, trouble } = get(path(ref));
  if (value || trouble?.code !== "unknown") return null;
  again ??= setTimeout(() => {
    again = null;
    void refresh(path(ref));
  }, 1500);
  return h(
    "div",
    { class: "coming" },
    h("p", {}, "This one hasn't reached this computer yet. We keep looking, so you can leave this page open."),
    h("p", { class: "muted" }, "If it doesn't come, the link may be wrong, or nobody who has it is here right now."),
  );
}

export function game(ref, part) {
  const page = onItsWay(ref) ?? ready(path(ref), (it) => whole(it, part));
  return Array.isArray(page)
    ? page
    : [view({ title: "Problem", lead: null }), h("div", { class: "wide" }, h("p", {}, back()), page)];
}

const back = () => link("All problems", "problems");

function whole(it, part) {
  if (part === "why" && app.jumped !== it.ref) {
    // came here to see why it pays this much
    app.jumped = it.ref;
    setTimeout(() => document.getElementById("why")?.scrollIntoView({ block: "center" }), 120);
  }
  const found = it.map?.states?.includes("f") || it.map?.counter;
  return [
    view({
      title: h("bdi", {}, it.title),
      lead: null,
      scene: { swan: Boolean(found) },
      kids: h(
        "div",
        { class: "slot-under" },
        kindLine(it),
        h("p", {}, "From ", who(it.host), ". ", timing(it), "."),
        h("p", {}, back()),
      ),
    }),
    h(
      "div",
      { class: "wide" },
      it.faults?.map(fault),
      !over(it) && keepTime(it),
      it.waiting &&
        h(
          "p",
          { class: "muted waiting" },
          it.held_back
            ? "The host's last page rests on something that nobody has handed over yet. Until it comes, nobody can check that page, so don't count on it."
            : "Some pages of this problem are still on their way. What you see here may be a little behind.",
        ),
      h("div", { class: "stage" }, stage(it)),
    ),
    layout(it),
  ];
}

function layout(it) {
  const what =
    it.about &&
    section(
      "What it is",
      {},
      it.about.split("\n").map((p) => h("p", { class: "about", dir: "auto" }, p)),
    );
  const how = section(
    "How it works",
    {},
    h(
      "ol",
      { class: "rulebook" },
      it.rules?.map((rule) => h("li", {}, rule)),
    ),
    programs(it),
  );
  if (it.play === "field")
    return columns(
      [editor(it), what, how, why(it), past(it)],
      [clockPart(it), board(it), source(it)],
      [what, editor(it), clockPart(it), board(it), how, why(it), past(it), source(it)],
    );
  return columns(
    [what, how, why(it), past(it)],
    [take(it), clockPart(it), board(it), source(it)],
    [what, take(it), clockPart(it), how, why(it), board(it), past(it), source(it)],
  );
}

const PROGRAM = {
  check: "It checks an answer",
  make: "It makes a case",
  find: "The host's own search",
  starter: "The program everybody starts from",
};

/** What the host wrote, so that nobody has to take part in something they can't read. */
const programs = (it) =>
  it.programs?.length > 0 &&
  h(
    "details",
    { class: "programs" },
    h("summary", {}, "The host's check, as everybody's computer runs it"),
    it.programs.map(({ name, source }) =>
      h(
        "div",
        { key: name },
        h("h3", {}, PROGRAM[name] ?? name),
        h("pre", { class: "said", tabindex: 0, "aria-label": PROGRAM[name] ?? name }, source),
      ),
    ),
  );

const columns = (left, right, one) =>
  h("div", { class: "spread" }, single() ? h("div", {}, one) : [h("div", {}, left), h("div", {}, right)]);

function fault(item) {
  return h(
    "div",
    { class: "note fault" },
    icon("warn"),
    h(
      "div",
      {},
      h("h2", {}, "This host broke a rule"),
      h(
        "p",
        {},
        who(item.who),
        ` ${item.say}. That was ${ago(item.at)}. Earlier rounds stand and what they paid is still owed. Nothing after it counts.`,
      ),
      h(
        "p",
        { class: "muted" },
        "Your computer found this by working the round out again. Anyone can check it: ",
        h("code", {}, String(item.ref).slice(0, 12)),
        ".",
      ),
    ),
  );
}

/* ---- the picture in the middle ---- */

function stage(it) {
  const map = it.map ?? {};
  if (map.kind === "tiles") return [found(map), lakeMap(map, it.ref)];
  if (map.kind === "record")
    return [
      recordLine(map, it),
      map.best && h("div", { class: "best" }, h("h2", {}, "The best answer so far"), picture(map.best)),
    ];
  if (map.kind === "sides") return sides(map, it);
  if (map.kind === "field")
    return (
      map.replay &&
      h(
        "div",
        { class: "best" },
        h("h2", {}, map.replay.kind === "text" ? "The best program so far" : "The last replay"),
        picture({ ...map.replay, note: map.note }),
        map.replay.kind === "text" &&
          open(it) &&
          button(
            "Start from this one",
            () => {
              const f = form(it.ref);
              f.text = map.replay.text;
              f.result = null;
              repaint();
              const box = document.getElementById("program");
              if (box) box.value = f.text;
              box?.focus();
            },
            { kind: "plain" },
          ),
      )
    );
  return null;
}

const found = (map) =>
  map.finds?.length > 0 &&
  h(
    "div",
    { class: "find-panel" },
    swan("black"),
    h(
      "div",
      {},
      h("h2", {}, "One case was enough."),
      map.finds.map((find) => h("p", {}, find.text, " Found by ", who(find.by), ".")),
    ),
  );

/** White swans on one side, a place for the black one on the other. */
function sides(map, it) {
  const flock = Math.min(map.tries ?? 0, 24);
  const settled = map.proof ?? map.counter;
  return h(
    "div",
    { class: `sides ${map.counter ? "broken" : map.proof ? "proved" : ""}` },
    h(
      "blockquote",
      { class: "sides-claim" },
      map.claim &&
        map.claim !== it.title && [
          h("p", { class: "kind" }, h("strong", {}, "The claim")),
          h("p", { class: "claim-text", dir: "auto" }, map.claim),
        ],
      h("p", { class: "big-line" }, map.counter ? "It is wrong." : map.proof ? "It is proved." : "It stands so far."),
    ),
    h(
      "div",
      { class: "sides-two" },
      h(
        "section",
        { class: "side" },
        h("h2", {}, "Those who looked"),
        flock > 0 &&
          h(
            "div",
            { class: "flock", "aria-hidden": true },
            [...Array(flock).keys()].map(() => swan("white")),
          ),
        h(
          "p",
          {},
          map.tries
            ? `${many(map.tries, "person", "people")} looked for a case that breaks it.${map.counter ? "" : " No answer that settles it has been opened yet. However many white swans you count, one black swan settles it."}`
            : "Nobody has looked yet. You could be the first.",
        ),
        map.proof && [h("p", {}, "Proof from ", who(map.proof.by), ": ", map.proof.text), picture(map.proof.picture)],
      ),
      h(
        "section",
        { class: "side dark" },
        h("h2", {}, map.counter ? "The case that breaks it" : "A case that breaks it"),
        swan(map.counter ? "black" : "wanted", "side-swan"),
        map.counter
          ? [
              h("p", {}, map.counter.text),
              picture(map.counter.picture),
              h("p", { class: "muted" }, "Found by ", who(map.counter.by), ` ${when(map.counter.at)}.`),
            ]
          : h(
              "p",
              {},
              settled ? "None, and there is a proof that there can't be." : "Nobody has found one. This place is free.",
            ),
      ),
    ),
  );
}

/* ---- taking part ---- */

const open = (it) => ["open", "closing"].includes(it.state) && !it.late;
const over = (it) => ["done", "stopped"].includes(it.state);
const LATE = "The last round has closed, so nothing more can be sent in. The answers are being opened and checked.";

function take(it) {
  if (over(it)) {
    return section(
      "Take part",
      {},
      h(
        "div",
        { class: "note" },
        h(
          "p",
          {},
          it.state === "done"
            ? "This one is finished. Everything it found is in the library."
            : "This game has stopped. Nothing new counts, so don't spend time on it.",
        ),
        h(
          "div",
          { class: "row" },
          link(
            it.state === "done" ? "Look in the library" : "Find another problem",
            it.state === "done" ? "library" : "problems",
            { kind: "btn plain" },
          ),
        ),
      ),
    );
  }
  if (it.late)
    return section(
      "Take part",
      {},
      h(
        "div",
        { class: "note" },
        h("p", {}, LATE),
      ),
    );
  if (it.readable === false)
    return section(
      "Take part",
      {},
      h(
        "div",
        { class: "note" },
        h(
          "p",
          {},
          "This version of PopperPad can't check this kind of problem, so it won't work on it. A newer version may.",
        ),
      ),
    );
  return section("Take part", {}, [it.play === "sweep" ? join(it) : [answer(it), agent(it), search(it)], placed(it)]);
}

/** Taking part without an idea of one's own: this computer looks for a better answer by itself. */
function search(it) {
  const f = form(it.ref);
  if (app.home.helper.state === "unable" || it.play === "field") return null;
  const press = (what) => () =>
    act("join", async () => {
      const got = await post(`${path(it.ref)}/${what}`, what === "join" ? { shards: 1 } : {});
      f.told = got.say;
      say(got.say ?? "Done.");
      await refresh("/api/games");
    });
  return h(
    "div",
    { class: "note" },
    h("h3", {}, it.joined ? "Your computer is looking too" : "Or let your computer look"),
    h(
      "p",
      {},
      it.joined
        ? "It tries to find a better answer within your limits, and seals its best one in each round."
        : "It searches within your limits, and seals the best answer it finds before each round closes.",
    ),
    app.home.helper.state === "off" &&
      h("p", { class: "muted" }, "Helping is off. Nothing runs until you turn it on at Home."),
    h(
      "div",
      { class: "row" },
      button(it.joined ? "Stop looking" : "Let it look", press(it.joined ? "leave" : "join"), {
        kind: "plain",
        busy: "join",
      }),
    ),
    f.told && h("p", { class: "told" }, f.told),
  );
}

function join(it) {
  const f = form(it.ref),
    size = it.pay?.size,
    unable = app.home.helper.state === "unable";
  const send = () =>
    act("join", async () => {
      const got = await post(`${path(it.ref)}/join`, { shards: f.shards });
      say(got.say ?? "You're in.");
      f.told = got.say;
      await refresh("/api/games");
    });
  const leave = () =>
    act("join", async () => {
      const got = await post(`${path(it.ref)}/leave`, {});
      f.told = got.say;
      await refresh("/api/games");
    });
  if (unable)
    return h(
      "div",
      { class: "note" },
      h("p", {}, "This computer can't run jobs, so it can't check patches. The puzzles by hand need no computer."),
      h("div", { class: "row" }, link("Show me a puzzle", "puzzle", { kind: "btn main" })),
    );
  return h(
    "div",
    { class: "note" },
    h("h3", {}, it.joined ? "Your computer is in" : "Let your computer check patches"),
    h(
      "div",
      { class: "ask" },
      h("span", {}, "Ask for"),
      h(
        "span",
        { class: "stepper", role: "group", "aria-label": "Patches each round" },
        h(
          "button",
          {
            type: "button",
            "aria-label": "Fewer",
            disabled: f.shards <= 1,
            onclick: () => {
              f.shards -= 1;
              repaint();
            },
          },
          "−",
        ),
        h("output", {}, f.shards),
        h(
          "button",
          {
            type: "button",
            "aria-label": "More",
            disabled: f.shards >= 999,
            onclick: () => {
              f.shards += 1;
              repaint();
            },
          },
          "+",
        ),
      ),
      h("span", {}, f.shards === 1 ? "patch each round" : "patches each round"),
    ),
    size &&
      h(
        "p",
        { class: "muted" },
        `One patch is ${many(size, it.piece ?? "piece")} to check. You may get fewer than you ask for, so that everyone gets some.`,
      ),
    // Quick patches need no warning.
    it.pay?.seconds >= 5 &&
      h(
        "p",
        { class: "muted" },
        `One patch takes one core about ${roughly(it.pay.seconds)} on average, so ${f.shards === 1 ? "this is" : `${num(f.shards)} are`} about ${roughly(it.pay.seconds * f.shards)} of work a round. Some take much longer.`,
      ),
    app.home.helper.state === "off" && h("p", {}, "Helping is off. Nothing runs until you turn it on at Home."),
    h(
      "div",
      { class: "row" },
      button(it.joined ? "Change it" : "Join", send, { kind: "main", busy: "join" }),
      it.joined && button("Leave", leave, { kind: "bare", busy: "join" }),
    ),
    f.told && h("p", { class: "told" }, f.told),
  );
}

const sending = (it) => {
  const last = it.steps?.at(-1);
  return `Sent in, it goes out sealed at once: nobody can read it before it is opened, the host included. Until ${when(it.closes_at)} a better one can replace it. This computer opens it ${last ? `between ${when(last.from)} and ${clock(last.to)}` : "after the round closes"}. PopperPad has to be running then, or it won't count.`;
};

function answer(it) {
  const f = form(it.ref),
    duel = it.play === "duel",
    { hint, proof, source: long } = formOf(it.family),
    proving = duel && proof && f.side === "proof";
  const run = (kind) => () => {
    let value;
    try {
      value = sent(it.family, f.text, proving);
    } catch (error) {
      f.result = { ok: false, say: error.message };
      repaint();
      return;
    }
    void act("answer", async () => {
      f.result = await post(`${path(it.ref)}/${kind}`, value, 120);
      if (kind === "enter") await refresh("/api/games");
      say(f.result.say);
    });
  };
  return h(
    "div",
    { class: "note" },
    h("h3", {}, duel ? "Settle it" : "Beat the record"),
    duel &&
      proof &&
      h(
        "div",
        { class: "filter two", role: "group", "aria-label": "What you have" },
        [
          ["counter", "A case that breaks it"],
          ["proof", "A proof"],
        ].map(([side, label]) =>
          h(
            "button",
            {
              type: "button",
              "aria-pressed": f.side === side ? "true" : "false",
              onclick: () => {
                f.side = side;
                repaint();
              },
            },
            label,
          ),
        ),
      ),
    h(
      "div",
      { class: "field" },
      h("label", { for: "answer" }, "Your answer"),
      h("p", { class: "hint", id: "answer-hint" }, proving ? proof : hint),
      h("textarea", {
        id: "answer",
        class: "code",
        rows: long || proving ? 12 : 4,
        spellcheck: "false",
        "aria-describedby": "answer-hint",
        value: f.text,
        oninput: (event) => {
          f.text = event.target.value;
          f.result = null;
        },
      }),
    ),
    h(
      "div",
      { class: "row" },
      button("Try it here", run("try"), { kind: "main", busy: "answer" }),
      open(it) &&
        f.result?.ok &&
        f.result.sent === undefined &&
        button("Send it in", run("enter"), { kind: "plain", busy: "answer" }),
    ),
    result(f),
    waiting(it),
    noRoom(it),
    h("p", { class: "muted" }, "Trying sends nothing. ", sending(it)),
  );
}

/** An answer that came in time but found no place. */
const noRoom = (it) =>
  open(it) &&
  it.no_room != null &&
  h(
    "p",
    { class: "told" },
    icon("ring"),
    h(
      "span",
      {},
      `There were too many newcomers in round ${num(it.no_room.round + 1)}, and the lot didn't fall on you. ${it.no_room.again ? "Your answer goes in again by itself." : ""}`,
    ),
  );

/** Newcomers share some places in each round. Whoever is one should know it, and how to get out of it. */
function placed(it) {
  if (!open(it) || it.place?.kind !== "new") return null;
  const { places, patches, resting, counts } = it.place;
  const text =
    it.play === "sweep"
      ? [
          `Newcomers share ${num(places)} places a round, and whoever has waited longest goes first. `,
          resting
            ? "Too few patches on your own place came back last time, so it rests for a round or more."
            : `You get a place of your own after ${many(patches, "more checked patch", "more checked patches")}.`,
        ]
      : [
          `You don't have a place of your own here yet. If more than ${num(places)} newcomers take part in a round, a lot decides who gets in. `,
          counts
            ? "Your own place comes from checking patches in frontiers that this host counts, or from a friend who has one."
            : "A friend who has a place of their own can share it with you.",
        ];
  return h("p", { class: "muted placed" }, text);
}

/** The best answer of one's own that waits here, whether a person or this computer found it. */
const waiting = (it) =>
  it.mine &&
  !it.late &&
  (it.play === "field" || it.mine.score > (it.record ?? 0)) &&
  h(
    "p",
    { class: "told" },
    icon("check"),
    h(
      "span",
      {},
      it.play === "duel"
        ? `${it.mine.by_hand ? "Your answer" : "Your computer found an answer that"} settles it. It is sealed, and nobody can read it before the round closes.`
        : `Your best so far: ${num(it.mine.score)}${it.map?.label ? " " + it.map.label : ""}${it.mine.by_hand ? "" : ", found by your computer"}. It is sealed, and a better one can replace it until the round closes.`,
    ),
  );

const result = (f) =>
  h(
    "div",
    { class: "result" },
    f.result && [
      h("p", { class: f.result.ok ? "yes" : "no" }, icon(f.result.ok ? "check" : "ring"), h("span", {}, f.result.say)),
      picture(f.result.picture),
    ],
  );

function editor(it) {
  const f = form(it.ref);
  const words = language("field");
  const starter = (it.map?.starter ?? "").replace(/^\s*\n/, "");
  f.text ||= starter;
  const lines = Math.max(8, f.text.split("\n").length);
  const run = (kind) => () =>
    act("answer", async () => {
      f.result = { ...(await post(`${path(it.ref)}/${kind}`, { source: f.text }, 120)), picture: null };
      say(f.result.say);
      if (kind === "enter") await refresh("/api/games");
    });
  const typed = (event) => {
    f.text = event.target.value;
    f.result = null;
    repaint();
  };
  // Enter keeps the indentation. Tab still leaves the box, so nobody gets stuck in it.
  const keys = (event) => {
    if (event.key !== "Enter" || event.isComposing) return;
    const box = event.target,
      before = box.value.slice(0, box.selectionStart),
      line = before.slice(before.lastIndexOf("\n") + 1),
      pad = /^ */.exec(line)[0] + (line.trimEnd().endsWith(":") ? "    " : "");
    event.preventDefault();
    box.setRangeText("\n" + pad, box.selectionStart, box.selectionEnd, "end");
    f.text = box.value;
    repaint();
  };
  return section(
    "Your program",
    { side: h("span", { class: "muted" }, `${num(it.map?.budget ?? 0)} steps for everyone`) },
    h(
      "p",
      { class: "hint", id: "program-hint" },
      "The language looks like Python. It can count and compare. It has no files, no clock and no internet. ",
      words.button,
    ),
    words.body,
    h(
      "div",
      { class: "editor" },
      h(
        "div",
        { class: "gutter", "aria-hidden": true },
        [...Array(lines).keys()].map((i) => h("span", {}, i + 1)),
      ),
      h("textarea", {
        class: "code",
        id: "program",
        rows: lines,
        wrap: "off",
        spellcheck: "false",
        autocapitalize: "off",
        "aria-label": "Your program",
        "aria-describedby": "program-hint",
        value: f.text,
        oninput: typed,
        onkeydown: keys,
      }),
    ),
    h(
      "div",
      { class: "row" },
      button("Practice run", run("try"), { kind: "main", busy: "answer" }),
      open(it) &&
        f.result?.ok &&
        f.result.sent === undefined &&
        button("Send it in", run("enter"), { kind: "plain", busy: "answer" }),
      starter &&
        f.text !== starter &&
        button(
          "Start over",
          () => {
            f.text = starter;
            f.result = null;
            repaint();
            const box = document.getElementById("program");
            if (box) box.value = f.text;
          },
          { kind: "bare" },
        ),
    ),
    result(f),
    waiting(it),
    noRoom(it),
    !over(it) && !it.late && it.readable !== false && agent(it),
    placed(it),
    quiet([
      "A practice run uses cases made up here, not the ones that count. ",
      over(it) ? "This one is finished, so nothing is sent any more." : it.late ? LATE : sending(it),
    ]),
  );
}

/* ---- the money question ---- */

/** Exactly the host's rule: pay = pot x distance / whole distance, rounded down at both ends. */
export function rise(pay, from, to) {
  const at = (score) =>
    (BigInt(pay.pot) * BigInt(Math.max(pay.start, Math.min(score, pay.target)) - pay.start)) /
    BigInt(pay.target - pay.start);
  return { before: Number(at(from)), after: Number(at(to)), pay: Number(at(to) - at(from)) };
}

function slide(label, value, min, max, set) {
  const id = "why-" + label.replace(/\W+/g, "-");
  return h(
    "div",
    { class: "slide" },
    h("label", { for: id }, label),
    h("input", {
      type: "range",
      id,
      min,
      max,
      value,
      oninput: (event) => {
        set(Number(event.target.value));
        repaint();
      },
    }),
    h("output", { for: id }, num(value)),
  );
}

function why(it) {
  const pay = it.pay,
    f = form(it.ref),
    unit = it.unit && it.unit !== "credits" ? it.unit : "units";
  let body = h("p", {}, it.pay_text, ".");
  if (pay && it.play === "sweep") {
    const one = pay.rate * pay.size;
    body = [
      h(
        "p",
        {},
        `Every checked ${it.piece ?? "piece"} pays the same: ${many(pay.rate, "unit")}. One patch ${pay.size === 1 ? "is one of them" : `holds ${num(pay.size)} of them`}.`,
      ),
      slide("Patches you check", f.checks, 1, 60, (n) => {
        f.checks = n;
      }),
      h(
        "p",
        { class: "sum" },
        `${num(f.checks)} × ${num(pay.size)} × ${num(pay.rate)} = `,
        h("strong", {}, `${num(f.checks * one)} ${unit}`),
      ),
      h(
        "p",
        {},
        "It doesn't depend on who you are, how fast you were, or how many others joined. Ten names earn what one name earns.",
      ),
    ];
  } else if (pay && (it.play === "relay" || (it.play === "field" && pay.pot > 0))) {
    const now = it.record ?? pay.start,
      aim = Math.max(now + 1, Math.min(f.aim ?? now + 1, pay.target)),
      sum = rise(pay, now, aim);
    body =
      now >= pay.target
        ? h("p", {}, "The goal is reached, so the whole pot has been earned.")
        : [
            h(
              "p",
              {},
              `The whole pot of ${num(pay.pot)} is for going from ${num(pay.start)} to ${num(pay.target)}${it.map?.label ? " " + it.map.label : ""}. Each round pays for the distance its best ${it.play === "field" ? "program" : "answer"} covered.`,
            ),
            slide("If you reach", aim, now + 1, pay.target, (n) => {
              f.aim = n;
            }),
            h(
              "p",
              { class: "sum" },
              `${num(sum.after)} − ${num(sum.before)} = `,
              h("strong", {}, `${num(sum.pay)} ${unit}`),
            ),
            h(
              "p",
              { class: "muted" },
              `${num(sum.after)} is ${num(pay.pot)} × ${num(aim - pay.start)} ÷ ${num(pay.target - pay.start)}.`,
              now > pay.start && ` ${num(sum.before)} was paid for reaching ${num(now)}.`,
            ),
            h(
              "p",
              {},
              "Holding an answer back earns nothing extra: the same distance pays the same, in one step or in ten.",
            ),
          ];
  } else if (pay && it.play === "duel") {
    body = [
      h(
        "p",
        {},
        `The host promised ${num(pay.pot)} for settling it.${formOf(it.family).proof ? " Proving it and breaking it pay the same." : ""}`,
      ),
      slide("Valid answers in the first round that has one", f.winners, 1, 6, (n) => {
        f.winners = n;
      }),
      h(
        "p",
        { class: "sum" },
        `${num(pay.pot)} ÷ ${num(f.winners)} = `,
        h("strong", {}, `${num(Math.floor(pay.pot / f.winners))} ${unit} each`),
      ),
      h(
        "p",
        {},
        "Who sent first inside a round makes no difference. People who share a place share its part, and all newcomers together count as one place.",
      ),
    ];
  } else if (it.play === "field") {
    body = h(
      "p",
      {},
      "This one pays nothing. It is for standing: your result, next to people near you. Prizes for places would reward whoever has the most computers.",
    );
  }
  return h(
    "section",
    { class: "part why", id: "why", "aria-labelledby": "why-title" },
    h("h2", { id: "why-title" }, "Why this much?"),
    h(
      "div",
      { class: "note" },
      body,
      (pay?.pot > 0 || pay?.rate > 0) &&
        h(
          "p",
          {},
          "It is the host's signed promise. Nobody holds it for you, and everybody can see whether it is kept.",
        ),
      h("p", { class: "muted" }, "Worked out on this page from the rules the host signed."),
    ),
  );
}

/* ---- where it stands ---- */

const clockPart = (it) => {
  const drawn = roundClock(it);
  return (
    drawn &&
    section(
      `Round ${num(it.round + 1)} of ${num(roundsIn(it))}`,
      { side: h("span", { class: "muted" }, PHASE[it.state]) },
      drawn,
    )
  );
};

function board(it) {
  const f = form(it.ref),
    extra = f.all ? get(`${path(it.ref)}?all=1`).value : null,
    rows = (extra ?? it).board ?? [];
  if (!rows.length) return null;
  const scored = it.play === "field" || it.play === "relay",
    earned = it.play !== "field" || it.pay?.pot > 0,
    counted = it.play !== "duel",
    name = it.play === "field" ? "Score" : scored ? "Best" : "Checked";
  return section(
    f.all ? "Everyone in it" : "People near you",
    {},
    h(
      "p",
      { class: "muted" },
      it.play === "field"
        ? "Everyone gets the same steps. We can check the answer. We can't check what help someone had."
        : "Same rate for everyone, whoever they are.",
    ),
    h(
      "table",
      { class: "board" },
      h(
        "thead",
        {},
        h(
          "tr",
          {},
          h("th", { scope: "col" }, "Who"),
          counted && h("th", { scope: "col" }, name),
          earned && h("th", { scope: "col" }, "Earned"),
        ),
      ),
      h(
        "tbody",
        {},
        rows.map((row) =>
          h(
            "tr",
            { class: row.who.me ? "me" : "", key: row.who.id },
            h("th", { scope: "row" }, who(row.who)),
            counted && h("td", {}, scored && row.best == null ? "none yet" : num(scored ? row.best : row.units)),
            earned && h("td", {}, num(row.paid)),
          ),
        ),
      ),
    ),
    button(
      f.all ? "Only people near me" : "Show everyone",
      () => {
        f.all = !f.all;
        repaint();
      },
      { kind: "link" },
    ),
  );
}

function past(it) {
  const rows = (Array.isArray(it.rounds) ? it.rounds : []).filter((row) => row.state === "done").reverse();
  if (!rows.length) return null;
  return [
    wave(),
    section(
      "Earlier rounds",
      {},
      h(
        "ol",
        { class: "rounds" },
        rows.map((row) =>
          h(
            "li",
            { key: "r" + row.n },
            h("strong", {}, `Round ${num(row.n + 1)}`),
            h(
              "span",
              {},
              row.by && [
                who(row.by),
                row.sharing > 1 && ` and ${many(row.sharing - 1, "other")}`,
                it.play === "duel"
                  ? " settled it. "
                  : ` reached ${num(row.best)}${it.measure ? " " + it.measure : ""}. `,
              ],
              row.note && `${row.note}. `,
              row.paid > 0 ? `${many(row.paid, "unit")} earned.` : it.pay?.pot !== 0 && "Nothing was paid.",
            ),
            h("span", { class: "muted" }, when(row.close)),
          ),
        ),
      ),
    ),
  ];
}

const source = (it) =>
  h(
    "details",
    { class: "source" },
    h("summary", {}, "Details for checking"),
    it.witnesses?.length > 0 &&
      h(
        "p",
        {},
        `Watched by `,
        it.witnesses.map((person, i) => [i > 0 && ", ", who(person)]),
        ". They note what arrived and when. An answer that was sealed and opened in time has to be counted: if the host leaves one out, every computer sees it.",
      ),
    h("p", { class: "muted" }, "The exact copy of these rules, for anyone who wants to replay the game."),
    h("p", {}, h("code", {}, it.source)),
    it.pay && h("p", { class: "muted" }, `${PLAY[it.play].name}, ${it.family}`),
  );
