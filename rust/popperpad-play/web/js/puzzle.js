// Work for a person: small puzzles, and Second Look, where the skill is knowing how sure to be.
import { h } from "./dom.js";
import { act, app, forget, post, repaint, say } from "./app.js";
import { icon, swan, who } from "./art.js";
import { button, link, ready, view } from "./ui.js";
import { many, num } from "./words.js";

const NEXT = "/api/puzzle",
  LOOK = "/api/puzzle?kind=look";
const DOUBT = ["Surely wrong", "Probably wrong", "Can't tell", "Probably right", "Surely right"];
export const doubt = (sure) => DOUBT[sure < 10 ? 0 : sure < 40 ? 1 : sure <= 60 ? 2 : sure <= 90 ? 3 : 4];

export function puzzle(which) {
  const look = which === "look";
  return [
    view({
      title: look ? "Second Look" : "By hand",
      lead: look ? "Somebody has to doubt. It may as well be you." : "Take your time. Nobody is timing you.",
      kids: h(
        "div",
        { class: "row slot-row" },
        look ? link("Puzzles instead", "puzzle") : link("Second Look instead", "puzzle/look"),
      ),
    }),
    h(
      "div",
      { class: "narrow" },
      ready(look ? LOOK : NEXT, (it) => (it.kind === "second-look" ? desk(it) : one(it))),
    ),
  ];
}

const state = (id) => (app.forms["puzzle " + id] ??= { value: null, result: null, sure: {} });

function one(it) {
  const f = state(it.id),
    done = f.result?.right;
  const send = () => {
    const wrong = lacking(it, f.value);
    if (wrong) {
      f.result = { right: false, say: wrong };
      repaint();
      return;
    }
    void act("puzzle", async () => {
      f.result = await post(`/api/puzzle/${encodeURIComponent(it.id)}`, { answer: f.value });
      say(f.result.say);
    });
  };
  const next = () => {
    delete app.forms["puzzle " + it.id];
    forget(NEXT);
    repaint();
    setTimeout(() => document.getElementById("puzzle-title")?.focus(), 400);
  };
  const set = (value) => {
    f.value = value;
    f.result = null;
    repaint();
  };
  const make = { number: aNumber, choice, beads, ruler }[it.kind];
  return h(
    "section",
    { class: "puzzle", "aria-labelledby": "puzzle-title" },
    h("h2", { id: "puzzle-title", tabindex: -1 }, it.prompt),
    it.parts?.hint && h("p", { class: "muted" }, it.parts.hint),
    make ? make(it, f, set, send, done) : h("p", {}, "This version doesn't know this kind of puzzle yet."),
    it.kind !== "choice" &&
      make &&
      !done &&
      h(
        "div",
        { class: "row" },
        button("Check it", send, { kind: "main", busy: "puzzle" }),
        button("Another one", next, { kind: "bare" }),
      ),
    h(
      "div",
      { class: "verdict" },
      f.result &&
        h(
          "div",
          { class: `note ${done ? "good" : ""}` },
          done && swan("black", "small-swan"),
          h(
            "div",
            {},
            h("p", { class: "big-line" }, done ? "You found it." : it.kind === "choice" ? "Look again." : "Not yet."),
            h("p", {}, f.result.say),
            done && f.result.xp > 0 && h("p", { class: "muted" }, "Added to your experience."),
          ),
        ),
    ),
    (done || (it.kind === "choice" && f.result)) &&
      h("div", { class: "row" }, button("Next one", next, { kind: "main" }), link("That's enough for today", "home")),
  );
}

function lacking(it, value) {
  if (it.kind === "number") return Number.isInteger(value) ? null : "Write a whole number first.";
  if (it.kind === "beads")
    return Array.isArray(value) && value.length === it.parts.count && value.every((v) => v !== null)
      ? null
      : "Give every bead a colour first.";
  if (it.kind === "ruler")
    return (value?.length ?? 0) === it.parts.marks
      ? null
      : `Put ${it.parts.marks} marks on the ruler. You have ${value?.length ?? 0}.`;
  return null;
}

const aNumber = (it, f, set, send, done) =>
  h(
    "form",
    {
      class: "one-number",
      novalidate: true,
      onsubmit: (event) => {
        event.preventDefault();
        send();
      },
    },
    h("label", { for: "number" }, `A number from ${num(it.parts.min)} to ${num(it.parts.max)}`),
    h("input", {
      id: "number",
      type: "number",
      inputmode: "numeric",
      min: it.parts.min,
      max: it.parts.max,
      readonly: done,
      value: f.value ?? "",
      oninput: (event) => set(Number.isNaN(event.target.valueAsNumber) ? null : event.target.valueAsNumber),
    }),
  );

const choice = (it, f, set, send) => [
  it.parts?.text && h("p", { class: "claim" }, it.parts.text),
  !f.result &&
    h(
      "div",
      { class: "row" },
      (it.answers ?? []).map((answer) =>
        button(
          answer.label,
          () => {
            f.value = answer.value;
            send();
          },
          { kind: "even", busy: "puzzle" },
        ),
      ),
    ),
];

function beads(it, f, set, send, done) {
  const { count, colours } = it.parts,
    value = f.value ?? Array(count).fill(null),
    bad = f.result?.marks ?? [];
  const turn = (i) => () => set(value.map((v, j) => (j === i ? (v === null ? 0 : (v + 1) % colours.length) : v)));
  return [
    h("p", { class: "muted" }, `Press a bead to change its colour: ${colours.join(" or ")}.`),
    h(
      "ol",
      { class: "beads" },
      value.map((v, i) =>
        h(
          "li",
          {},
          h(
            "button",
            {
              type: "button",
              class: `bead b${v ?? "none"} ${bad.includes(i) ? "bad" : ""}`,
              disabled: done,
              "aria-label": `Bead ${i + 1}: ${v === null ? "no colour yet" : colours[v]}`,
              onclick: turn(i),
            },
            h("span", { "aria-hidden": true }, v === null ? "" : colours[v][0].toUpperCase()),
          ),
          h("span", { "aria-hidden": true }, i + 1),
        ),
      ),
    ),
  ];
}

function ruler(it, f, set, send, done) {
  const { length, marks } = it.parts,
    value = f.value ?? [];
  const flip = (at) => () =>
    set(value.includes(at) ? value.filter((v) => v !== at) : [...value, at].sort((a, b) => a - b));
  const gaps = value.flatMap((a, i) => value.slice(i + 1).map((b) => b - a)).sort((a, b) => a - b),
    twice = gaps.filter((gap, i) => gaps.indexOf(gap) !== i);
  return [
    h(
      "ol",
      { class: "ticks" },
      [...Array(length + 1).keys()].map((at) =>
        h(
          "li",
          {},
          h(
            "button",
            {
              type: "button",
              class: "ruler-tick",
              "aria-pressed": value.includes(at) ? "true" : "false",
              disabled: done || (value.length >= marks && !value.includes(at)),
              "aria-label": `Mark at ${at}`,
              onclick: flip(at),
            },
            h("span", {}, at),
          ),
        ),
      ),
    ),
    h(
      "p",
      { class: "muted" },
      `${value.length} of ${many(marks, "mark")}. `,
      gaps.length
        ? `Gaps: ${gaps.join(", ")}${twice.length ? `. ${[...new Set(twice)].join(" and ")} twice` : ""}.`
        : "",
    ),
  ];
}

/* ---- Second Look ---- */

function desk(it) {
  const f = state(it.id),
    done = f.result?.truth,
    looks = f.looks ?? it.parts.looks ?? 0,
    seen = {
      ...Object.fromEntries(it.parts.items.filter((item) => item.seen != null).map((item) => [item.id, item.seen])),
      ...f.seen,
    };
  const peek = (id) => () =>
    act("peek", async () => {
      const got = await post(`/api/puzzle/${it.id}`, { look: id });
      (f.seen ??= {})[id] = got.right;
      f.looks = got.looks;
      f.sure[id] = got.right ? 100 : 0;
      say(got.say);
    });
  const send = () =>
    act("puzzle", async () => {
      f.result = await post(`/api/puzzle/${it.id}`, {
        answer: Object.fromEntries(it.parts.items.map((item) => [item.id, f.sure[item.id] ?? 50])),
      });
      say(f.result.say);
      setTimeout(() => document.getElementById("verdict")?.focus(), 80);
    });
  const again = () => {
    delete app.forms["puzzle " + it.id];
    forget(LOOK);
    repaint();
    scrollTo(0, 0);
  };
  return h(
    "section",
    { class: "puzzle", "aria-labelledby": "puzzle-title" },
    done &&
      h(
        "div",
        { class: "note good verdict-note" },
        h(
          "div",
          {},
          h("h2", { id: "verdict", tabindex: -1 }, `${num(f.result.score)} out of 100`),
          h("p", {}, f.result.say.replace(/^\d+ out of 100\. /, "")),
          h(
            "div",
            { class: "row" },
            button("Five more", again, { kind: "main" }),
            link("That's enough for today", "home"),
          ),
        ),
      ),
    h("h2", { id: "puzzle-title", tabindex: -1 }, it.prompt),
    !done &&
      h(
        "p",
        {},
        "Slide to say how sure you are. ",
        h("strong", {}, looks ? `You may check ${looks} of them.` : "No more checks left."),
        " Being sure and wrong costs the most. Being unsure costs little.",
      ),
    h(
      "ol",
      { class: "desk" },
      it.parts.items.map((item) => {
        const sure = f.sure[item.id] ?? 50,
          truth = done?.find((t) => t.id === item.id),
          known = seen[item.id];
        return h(
          "li",
          { key: item.id, class: truth ? (truth.right ? "was-right" : "was-wrong") : "" },
          h("p", { class: "desk-claim" }, item.claim),
          h(
            "p",
            { class: "muted" },
            "From ",
            who(item.by),
            known != null && !done ? `. You checked it: ${known ? "right" : "wrong"}.` : ".",
          ),
          truth
            ? h(
                "p",
                { class: "truth" },
                icon(truth.right ? "check" : "cross"),
                h("span", {}, h("strong", {}, truth.right ? "Right. " : "Wrong. "), truth.why, ` You said ${sure}%.`),
              )
            : h(
                "div",
                { class: "sure" },
                h("label", { for: "sure-" + item.id }, "How sure are you that it's right?"),
                h("input", {
                  type: "range",
                  id: "sure-" + item.id,
                  min: 0,
                  max: 100,
                  step: 5,
                  value: sure,
                  disabled: known != null,
                  "aria-valuetext": `${sure}%, ${doubt(sure).toLowerCase()}`,
                  oninput: (event) => {
                    f.sure[item.id] = Number(event.target.value);
                    repaint();
                  },
                }),
                h("output", {}, h("strong", {}, `${sure}%`), " ", doubt(sure)),
                known == null && looks > 0 && button("Check this one", peek(item.id), { kind: "plain", busy: "peek" }),
              ),
        );
      }),
    ),
    !done && h("div", { class: "row" }, button("Show me the truth", send, { kind: "main", busy: "puzzle" })),
  );
}
