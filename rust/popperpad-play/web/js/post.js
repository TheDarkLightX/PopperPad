// Post a problem. The form says, before anything is sent, the most it can cost the person who asks.
import { h } from "./dom.js";
import { act, app, get, go, post, refresh, repaint, toast } from "./app.js";
import { button, field, link, number, ready, section, view } from "./ui.js";
import { single } from "./charts.js";
import { example, familyFields, readParams } from "./family.js";
import { many, num, PLAY, span } from "./words.js";

const HOUR = 3600;
const PACE = { "10 minutes": 600, "1 hour": HOUR, "6 hours": 6 * HOUR, "1 day": 24 * HOUR, "1 week": 168 * HOUR };

/** The size of a patch follows from the settings. A family without a cut leaves it to the person who asks. */
export const sizeOf = (f, family) => (Number.isInteger(f.params.size) ? f.params.size : (family?.cut?.size ?? f.size));

const fresh = () => ({
  play: "sweep",
  family: null,
  params: {},
  title: "",
  about: "",
  cause: "",
  work: 6 * HOUR,
  rounds: 10,
  count: 20,
  size: 100,
  rate: 1,
  budget: 5,
  pot: 1000,
  start: 0,
  target: 10,
});

/** The most the host can come to owe: the same sum as `Terms.most_paid` in the rules. */
export function mostOwed(f) {
  if (f.play !== "sweep") return f.pot;
  return f.rate * f.size * Math.min(f.count, f.budget * f.rounds);
}

export function lasts(f) {
  return f.play === "sweep" ? f.rounds * f.work : f.rounds * (f.work + 2 * Math.min(f.work, HOUR));
}

export const postProblem = () => [
  view({
    title: "Post a problem",
    lead: "Anyone who gets it can check it. You choose what it is worth to you.",
    kids: h("p", { class: "slot-row" }, link("All problems", "problems")),
  }),
  ready("/api/families", ({ families }) => body(families)),
];

function body(families) {
  const f = (app.forms.post ??= fresh()),
    fit = families.filter((family) => family.plays.includes(f.play));
  let family = fit.find((item) => item.name === f.family);
  if (!family && fit.length) {
    family = fit[0];
    f.family = family.name;
    f.params = example(family);
  }
  const cut = Number.isInteger(f.params.size) || family?.cut,
    size = sizeOf(f, family);
  const piece = (family?.piece ?? "piece").replace(/^./, (c) => c.toUpperCase());
  const n = (name, label, options = {}) =>
    field(label, number(f, name, { min: 1, ...options }), { id: "f-" + name, hint: options.hint });
  const friends = f.play === "sweep" ? null : get("/api/people").value?.people?.filter((p) => p.friend).length;
  const send = () => {
    let params;
    try {
      if (!family) throw new Error("Pick what kind of thing this is first.");
      if (f.title.trim().length < 4) throw new Error("Give it a title people will understand.");
      params = readParams(family, f.params);
      for (const [name, label] of f.play === "sweep"
        ? [
            ["count", "Patches"],
            ...(cut ? [] : [["size", `${piece}s in one patch`]]),
            ["budget", "Patches in each round"],
          ]
        : [])
        if (!(f[name] >= 1)) throw new Error(`${label} needs a number above 0.`);
      if (["relay", "duel"].includes(f.play) && !(f.pot >= 1)) throw new Error("Say what it is worth to you.");
      if (f.play === "field" && !(f.pot >= 0)) throw new Error("Say what it is worth to you. It can be 0.");
      if (["relay", "field"].includes(f.play) && !(f.target > f.start))
        throw new Error("The goal has to be above the start.");
    } catch (error) {
      f.wrong = error.message;
      repaint();
      document.getElementById("wrong")?.focus();
      return;
    }
    f.wrong = null;
    const terms =
      f.play === "sweep"
        ? { size, count: f.count, rate: f.rate, budget: f.budget }
        : {
            pot: f.pot,
            start: f.play === "duel" ? 0 : f.start,
            target: f.play === "duel" ? 1 : f.target,
          };
    void act("post", async () => {
      const made = await post("/api/games", {
        draft: {
          title: f.title.trim(),
          about: f.about.trim(),
          cause: f.cause.trim() || family.cause || null,
          play: f.play,
          family: family.name,
          params,
          unit: "credits",
          work: f.work,
          rounds: f.rounds,
          ...terms,
        },
      });
      delete app.forms.post;
      await refresh("/api/games");
      toast("Posted. It reaches others as soon as somebody is connected.");
      go(`problems/${encodeURIComponent(made.ref)}`);
    });
  };
  return h(
    "div",
    { class: "spread post" },
    h(
      "form",
      {
        novalidate: true,
        onsubmit: (event) => {
          event.preventDefault();
          send();
        },
      },
      h("h2", {}, "What do you want to know?"),
      field(
        "Title",
        h("input", {
          type: "text",
          id: "f-title",
          maxlength: 80,
          value: f.title,
          oninput: (event) => {
            f.title = event.target.value;
            repaint();
          },
        }),
        { id: "f-title", hint: "Say it the way you'd say it to a neighbour." },
      ),
      field(
        "Why it matters",
        h("textarea", {
          id: "f-about",
          rows: 3,
          maxlength: 2000,
          value: f.about,
          oninput: (event) => {
            f.about = event.target.value;
          },
        }),
        { id: "f-about" },
      ),
      field(
        "Good cause, if any",
        h("input", {
          type: "text",
          id: "f-cause",
          maxlength: 60,
          value: f.cause,
          oninput: (event) => {
            f.cause = event.target.value;
            repaint();
          },
        }),
        {
          id: "f-cause",
          hint: family?.cause ? `Leave it empty for "${family.cause}".` : "Two or three words, like: safer devices.",
        },
      ),
      h(
        "fieldset",
        { class: "plays" },
        h("legend", { class: "as-h2" }, "How should people work on it?"),
        Object.entries(PLAY).map(([play, { name, line }]) =>
          h(
            "label",
            { class: "pick" },
            h("input", {
              type: "radio",
              name: "play",
              value: play,
              checked: f.play === play,
              onchange: () => {
                f.play = play;
                f.family = null;
                repaint();
              },
            }),
            h("span", {}, h("strong", {}, name + ". "), line),
          ),
        ),
      ),
      friends === 0 &&
        h(
          "div",
          { class: "note" },
          h(
            "p",
            {},
            "Answers to this kind are sealed, so somebody besides you has to see them arrive in time. That takes a friend: you vouch for each other, and their computer notes what comes in.",
          ),
          h("div", { class: "row" }, link("Invite a friend first", "swaps/invite", { kind: "btn plain" })),
        ),
      friends > 0 &&
        h(
          "p",
          { class: "muted" },
          friends > 2
            ? "Answers to this kind are sealed. Friends who were here last keep time, always an odd number of them, so that nobody has to take your word for what arrived."
            : "Answers to this kind are sealed. A friend who was here last keeps time, so that nobody has to take your word for what arrived. With three friends it goes on when one computer is off.",
        ),
      field(
        "What kind of thing is it?",
        h(
          "select",
          {
            id: "f-family",
            onchange: (event) => {
              f.family = event.target.value;
              f.params = example(families.find((item) => item.name === f.family));
              repaint();
            },
          },
          fit.map((item) => h("option", { value: item.name, selected: item.name === f.family }, item.title)),
        ),
        { id: "f-family", hint: family?.about },
      ),
      family && familyFields(family, f.params),
      h(
        "fieldset",
        {},
        h("legend", { class: "as-h2" }, "How much, and for what?"),
        h(
          "div",
          { class: "fields" },
          f.play === "sweep" && [
            n("count", "Patches in all"),
            !cut && n("size", `${piece}s in one patch`),
            n("rate", `Units for each ${piece.toLowerCase()}`, { min: 0 }),
            n("budget", "Patches in each round"),
          ],
          f.play !== "sweep" &&
            n("pot", f.play === "duel" ? "Units for settling it" : "Units for the whole way", {
              min: f.play === "field" ? 0 : 1,
            }),
          ["relay", "field"].includes(f.play) && [
            n("start", `Best known now${family?.measure ? ` (${family.measure})` : ""}`, { min: 0 }),
            n("target", `Goal${family?.measure ? ` (${family.measure})` : ""}`),
          ],
          field(
            "One round lasts",
            h(
              "select",
              {
                id: "f-work",
                onchange: (event) => {
                  f.work = Number(event.target.value);
                  repaint();
                },
              },
              Object.entries(PACE).map(([label, value]) => h("option", { value, selected: value === f.work }, label)),
            ),
            { id: "f-work" },
          ),
          n("rounds", "Rounds", { max: 10000 }),
        ),
      ),
      single() && preview(f, size),
      h("p", { class: "wrong", id: "wrong", tabindex: -1, role: "alert" }, f.wrong),
      h(
        "div",
        { class: "row after" },
        button("Post it", send, { kind: "main", busy: "post" }),
        link("Not now", "problems", { kind: "btn bare" }),
      ),
    ),
    !single() && h("div", { class: "beside" }, preview(f, size)),
  );
}

function preview(f, size) {
  const most = mostOwed({ ...f, size }),
    sure = Number.isFinite(most) && Number.isFinite(f.rounds);
  return section(
    "What this can cost you",
    {},
    h(
      "div",
      { class: "note" },
      h(
        "p",
        { class: "cost" },
        sure ? (most ? [h("strong", {}, num(most)), " units at most"] : "Nothing") : "Fill in the numbers",
      ),
      sure &&
        f.play === "sweep" &&
        h(
          "p",
          { class: "sum" },
          `${many(f.rate, "unit")} × ${num(size)} × ${num(Math.min(f.count, f.budget * f.rounds))} patches`,
        ),
      sure &&
        f.play === "sweep" &&
        f.count > f.budget * f.rounds &&
        h(
          "p",
          {},
          `Only ${num(f.budget * f.rounds)} of your ${num(f.count)} patches fit into ${many(f.rounds, "round")}.`,
        ),
      ["relay", "field"].includes(f.play) &&
        most > 0 &&
        h("p", {}, "You owe all of it only if somebody reaches the goal. Every step pays its part."),
      f.play === "duel" &&
        h("p", {}, "You owe it once, to whoever settles the claim first. If nobody does, you owe nothing."),
      sure && !most && h("p", {}, "People do this for standing or for thanks. Nobody is owed anything."),
      most > 0 &&
        h(
          "p",
          {},
          "These are promises: your computer owes that much work to the people who helped. It isn't money. If you don't keep them, your track record shows it.",
        ),
      sure &&
        h(
          "p",
          { class: "muted" },
          `It runs for ${span(lasts(f))} at most. Your computer has to be on when a round ends, or players wait.`,
        ),
    ),
  );
}
