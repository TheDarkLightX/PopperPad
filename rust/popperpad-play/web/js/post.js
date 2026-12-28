// Post a problem. The form says, before anything is sent, the most it can cost the person who asks.
import { h } from "./dom.js";
import { act, app, get, go, post, refresh, repaint, toast } from "./app.js";
import { button, field, link, number, ready, section, view } from "./ui.js";
import { single } from "./charts.js";
import { example, familyFields, readParams } from "./family.js";
import { many, num, PLAY, span, when } from "./words.js";
import { who } from "./art.js";
import { language } from "./language.js";

const HOUR = 3600;
const PACE = { "10 minutes": 600, "1 hour": HOUR, "6 hours": 6 * HOUR, "1 day": 24 * HOUR, "1 week": 168 * HOUR };

/** The size of a patch follows from the settings. A family without a cut leaves it to the person who asks. */
export const sizeOf = (f, family) => (Number.isInteger(f.params.size) ? f.params.size : (family?.cut?.size ?? f.size));

/** What somebody comes with, in their own words. The first is the shortest way to a result that settles something. */
const HAVE = [
  ["duel", "I have a claim.", "Find a case that breaks it, or a proof."],
  ["relay", "I have a record.", "Find something better. Pay is for how far it moves."],
  ["sweep", "I have a long list.", "Check it patch by patch, with many hands. Every checked patch pays the same."],
  ["field", "I want the best program.", "Everybody writes one, and all get the same number of steps."],
];
const SHARE = {
  duel: "If several settle it in the same round, they share the reward. Being first by a minute earns nothing.",
  relay: "Equal best answers in the same round share. Being first by a minute earns nothing.",
  sweep: "Nobody earns more for a faster computer in one patch. They only get through more of them.",
  field: "What the programs are tried on is drawn after all of them are sealed, the same for everybody.",
};

/** What happens to the answers and to the promise, before anybody fills in a form. */
const deal = (play) =>
  h(
    "ol",
    { class: "rulebook deal" },
    h("li", {}, "Everybody's computer checks each answer again, so nobody has to believe the finder."),
    h("li", {}, SHARE[play]),
    h(
      "li",
      {},
      "The reward is your signed promise of computer time. Nobody holds it for you, and everybody can see whether you keep it.",
    ),
  );

const fresh = () => ({
  play: "duel",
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
  ready("/api/families", ({ families, ready: made }) => body(families, made ?? [])),
];

/** What is posted. Says in words what is missing. */
function drafted(f, family, cut) {
  if (!family) throw new Error("Pick what kind of thing this is first.");
  const params = readParams(family, f.params),
    need = (name, label, least = 1) => {
      if (!(f[name] >= least)) throw new Error(`${label} needs a number${least ? " above 0" : ", and 0 is fine"}.`);
    };
  need("rounds", "Rounds");
  let terms;
  if (f.play === "sweep") {
    need("count", "Patches in all");
    if (!cut) need("size", "One patch");
    need("rate", "The pay", 0);
    need("budget", "Patches in each round");
    terms = { size: sizeOf(f, family), count: f.count, rate: f.rate, budget: f.budget };
  } else {
    need("pot", "What it is worth to you", f.play === "field" ? 0 : 1);
    if (f.play !== "duel" && !(f.target > f.start)) throw new Error("The goal has to be above the start.");
    terms = { pot: f.pot, start: f.play === "duel" ? 0 : f.start, target: f.play === "duel" ? 1 : f.target };
  }
  return {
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
  };
}

let wait = null;
/** Ask the server what this would come to, a moment after the last change. Nothing is posted by that. */
function rehearse(f, family, cut) {
  let draft = null;
  try {
    draft = drafted(f, family, cut);
  } catch {
    /* not complete yet */
  }
  const asked = draft && JSON.stringify({ ...draft, title: "", about: "" });
  if (asked === f.asked) return;
  f.asked = asked;
  f.look = null;
  f.refused = null;
  clearTimeout(wait);
  if (!draft) return;
  wait = setTimeout(async () => {
    try {
      const look = await post("/api/games", { draft, look: true });
      if (f.asked === asked) f.look = look;
    } catch (error) {
      if (f.asked === asked) f.refused = error.message;
    }
    repaint();
  }, 400);
}

/** A blank form is hard. These are problems worth asking, with numbers that make sense. */
function readyMade(all, families, f) {
  const made = all.filter((item) => item.play === f.play);
  if (!made.length || f.title || f.about) return null;
  const take = (item) => () => {
    const { params, ...rest } = item,
      family = families.find((row) => row.name === item.family && row.plays.includes(item.play));
    Object.assign(f, rest, { params: example({ example: params }), cause: family?.cause ?? "" });
    repaint();
    document.getElementById("f-title")?.focus();
  };
  return h(
    "fieldset",
    { class: "ready-made" },
    h("legend", { class: "as-h2" }, "Take one that is ready"),
    h(
      "ul",
      { class: "plain-list" },
      made.map((item) =>
        h(
          "li",
          { key: item.title },
          h("strong", {}, item.title),
          button("Start from this", take(item), { kind: "link", name: `Start from this: ${item.title}` }),
        ),
      ),
    ),
    h("p", { class: "muted" }, "Or ask your own question:"),
  );
}

/** Sealed answers need somebody besides the host who sees them arrive. */
function sealed(play) {
  const friends = play === "sweep" ? null : get("/api/people").value?.people?.filter((p) => p.friend).length;
  if (friends === 0)
    return h(
      "div",
      { class: "note" },
      h(
        "p",
        {},
        "Answers to this kind are sealed, so somebody besides you has to see them arrive in time. That takes a friend: you vouch for each other, and their computer notes what comes in. A long list needs nobody.",
      ),
      h("div", { class: "row" }, link("Invite a friend first", "swaps/invite", { kind: "btn plain" })),
    );
  return (
    friends > 0 &&
    h(
      "p",
      { class: "muted" },
      friends > 2
        ? "Answers to this kind are sealed. Friends who were here last keep time, always an odd number of them, so that nobody has to take your word for what arrived."
        : "Answers to this kind are sealed. A friend who was here last keeps time, so that nobody has to take your word for what arrived. With three friends it goes on when one computer is off.",
    )
  );
}

function body(families, made) {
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
  const words = language("post");
  const send = () => {
    let draft;
    try {
      if (f.title.trim().length < 4) throw new Error("Give it a title people will understand.");
      draft = drafted(f, family, cut);
    } catch (error) {
      f.wrong = error.message;
      repaint();
      document.getElementById("wrong")?.focus();
      return;
    }
    f.wrong = null;
    void act("post", async () => {
      const made = await post("/api/games", { draft });
      delete app.forms.post;
      await refresh("/api/games");
      toast("Posted. It reaches others as soon as somebody is connected.");
      go(`problems/${encodeURIComponent(made.ref)}`);
    });
  };
  rehearse(f, family, cut);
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
      h(
        "fieldset",
        { class: "plays" },
        h("legend", { class: "as-h2" }, "What do you have?"),
        HAVE.map(([play, have, line]) =>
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
            h("span", {}, h("strong", {}, have), ` ${line} `, h("span", { class: "muted" }, PLAY[play].name)),
          ),
        ),
      ),
      deal(f.play),
      sealed(f.play),
      readyMade(made, families, f),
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
        {
          id: "f-title",
          hint:
            f.play === "duel"
              ? 'The claim itself, like "No ruler with 9 marks is shorter than 45".'
              : "Say it the way you'd say it to a neighbour.",
        },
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
      field(
        "What kind of thing is it?",
        h(
          "select",
          {
            id: "f-family",
            onchange: (event) => {
              f.family = event.target.value;
              f.params = example(fit.find((item) => item.name === f.family));
              repaint();
            },
          },
          fit.map((item) => h("option", { value: item.name, selected: item.name === f.family }, item.title)),
        ),
        { id: "f-family", hint: family?.about },
      ),
      family?.name === "pocket" && [words.button, words.body],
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
            n("target", `Goal${family?.measure ? ` (${family.measure})` : ""}`, {
              hint: "The units are spread evenly over the way there. Out of reach means that part is never paid.",
            }),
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
  // The server knows exactly. Until it has answered, the same sum is done here.
  const look = f.look ?? { size, count: f.count, most: mostOwed({ ...f, size }) },
    most = look.most,
    sure = Number.isFinite(most) && Number.isFinite(f.rounds),
    fits = Math.min(look.count, f.budget * f.rounds);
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
        h("p", { class: "sum" }, `${many(f.rate, "unit")} × ${num(look.size)} × ${many(fits, "patch", "patches")}`),
      sure &&
        f.play === "sweep" &&
        look.count > fits &&
        h("p", {}, `Only ${num(fits)} of your ${num(look.count)} patches fit into ${many(f.rounds, "round")}.`),
      sure &&
        f.play === "sweep" &&
        look.count < f.count &&
        h("p", {}, `These settings make ${many(look.count, "patch", "patches")} and no more.`),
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
          look.ends
            ? `It opens ${when(look.opens)} and ends ${when(look.ends)} at the latest.`
            : `It runs for ${span(lasts(f))} at most.`,
          " Your computer has to be on when a round ends, or players wait.",
        ),
      look.witnesses?.length > 0 &&
        h(
          "p",
          { class: "muted" },
          look.witnesses.map((person, i) => [i > 0 && (i === look.witnesses.length - 1 ? " and " : ", "), who(person)]),
          look.witnesses.length === 1 ? " keeps time." : " keep time.",
        ),
      f.refused && h("p", { class: "wrong", role: "status" }, `This can't be posted yet. ${f.refused}`),
    ),
  );
}
