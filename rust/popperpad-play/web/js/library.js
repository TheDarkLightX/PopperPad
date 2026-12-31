// Library: what is known, and why. Every claim can be checked again here, by this computer.
import { h } from "./dom.js";
import { act, app, get, post, repaint, say } from "./app.js";
import { icon, swan, who } from "./art.js";
import { button, empty, sorry, view } from "./ui.js";
import { many, num, when } from "./words.js";

const LOOK = {
  "stands so far": ["stands", () => swan("white", "claim-swan"), "Stands so far"],
  "all checked": ["proved", () => h("span", { class: "claim-swan stamp" }, icon("check")), "All checked"],
  "proved wrong": ["fell", () => swan("black", "claim-swan"), "Proved wrong"],
  settled: ["proved", () => h("span", { class: "claim-swan stamp" }, icon("check")), "Settled"],
  "best so far": ["leads", () => h("span", { class: "claim-swan stamp" }, icon("up")), "Best so far"],
  "not settled": ["open", () => h("span", { class: "claim-swan fog" }), "Not settled"],
};

let wait = null;

export function library(parts) {
  const f = (app.forms.library ??= { typed: "", asked: "" }),
    path = `/api/library?query=${encodeURIComponent(f.asked)}`,
    { value, trouble } = get(path);
  const typed = (event) => {
    f.typed = event.target.value;
    clearTimeout(wait);
    wait = setTimeout(() => {
      f.asked = f.typed.trim();
      repaint();
    }, 250);
  };
  if (value) f.last = value;
  const items = value || f.last ? ((value ?? f.last).items ?? []) : null,
    first = parts?.[0];
  const kept = items?.filter((item) => !f.state || item.state === f.state) ?? [];
  const sorted = first ? [...kept].sort((a, b) => (b.ref === first) - (a.ref === first)) : kept;
  const sort = (state, label) => {
    const count = state ? items.filter((item) => item.state === state).length : items.length;
    return (
      count > 0 &&
      h(
        "button",
        {
          type: "button",
          "aria-pressed": (f.state ?? null) === state ? "true" : "false",
          onclick: () => {
            f.state = state;
            repaint();
          },
        },
        `${label} ${num(count)}`,
      )
    );
  };
  return [
    view({
      title: "Library",
      lead: "Don't take anybody's word for it. Every claim here can be checked again on this computer.",
      kids: h(
        "div",
        { class: "search" },
        h("label", { for: "search" }, "Find a claim"),
        h("input", { type: "search", id: "search", value: f.typed, oninput: typed, autocomplete: "off" }),
      ),
    }),
    h(
      "div",
      { class: "wide" },
      trouble && !items
        ? sorry(trouble)
        : !items
          ? h("div", { class: "coming", "aria-busy": "true" }, h("p", { class: "muted plain" }, "Looking..."))
          : !items.length
            ? empty(
                f.asked ? "Nothing like that here" : "The shelves are empty",
                f.asked
                  ? "Try fewer words, or ask for it as a problem."
                  : "Claims arrive when a game ends or somebody answers a question.",
                h("a", { class: "btn plain", href: "#/problems/new" }, "Post it as a problem"),
              )
            : [
                h(
                  "div",
                  { class: "filter", role: "group", "aria-label": "Show" },
                  sort(null, "All"),
                  Object.entries(LOOK).map(([state, [, , word]]) => sort(state, word)),
                ),
                h("p", { class: "unseen", role: "status" }, many(sorted.length, "claim")),
                h("ul", { class: "claims" }, sorted.map(claim)),
              ],
    ),
  ];
}

function claim(item) {
  const [cls, art, word] = LOOK[item.state] ?? LOOK["not settled"],
    done = app.forms["check " + item.ref],
    key = "check " + item.ref;
  const check = () =>
    act(key, async () => {
      const got = await post(`/api/library/${encodeURIComponent(item.ref)}/check`, {}, 120);
      app.forms[key] = got;
      say(got.say);
    });
  return h(
    "li",
    { class: `claim-row ${cls}`, key: item.ref },
    art(),
    h(
      "div",
      {},
      h("h2", {}, h("bdi", {}, item.claim)),
      h("p", {}, h("strong", {}, word + ". "), item.rests_on && h("span", {}, item.rests_on, ". ")),
      h(
        "p",
        { class: "muted" },
        "From ",
        who(item.by),
        `, ${when(item.at)}.`,
        item.checks > 0 && ` Checked by ${many(item.checks, "person", "people")}.`,
      ),
      done &&
        h(
          "p",
          { class: `told ${done.ok ? "yes" : "no"}` },
          icon(done.ok ? "check" : "ring"),
          h("span", {}, done.say, " ", h("span", { class: "muted" }, `${num(done.ms)} ms`)),
        ),
    ),
    button(app.busy.has(key) ? "Checking..." : done ? "Check it again" : "Check it myself", check, {
      kind: "plain",
      busy: key,
      name: `${done ? "Check it again" : "Check it myself"}: ${item.claim}`,
    }),
  );
}
