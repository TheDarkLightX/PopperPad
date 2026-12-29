// Problems: what can I work on?
import { h, s, drawing } from "./dom.js";
import { app, get, repaint } from "./app.js";
import { birdShape, swanShape, who } from "./art.js";
import { bar, empty, link, ready, view, wave } from "./ui.js";
import { lakeMap } from "./lakemap.js";
import { many, num, PHASE, PLAY, share, when } from "./words.js";
export { game } from "./game.js";

/** The list says how many rounds there are. One game's page has the rounds themselves and says it in its clock. */
export const roundsIn = (game) =>
  Array.isArray(game.rounds) ? (game.clock?.rounds ?? game.rounds.length) : game.rounds;

export function timing(game) {
  if (game.state === "soon") return `Opens ${when(game.opens)}`;
  if (game.state === "done") return `Finished ${when(game.closes_at)}`;
  if (game.state === "stopped") return "Stopped";
  return `Round ${num(game.round + 1)} of ${num(roundsIn(game))}, until ${when(game.closes_at)}`;
}

/** A field-guide plate for each way to play. It shows the real state of the game, not decoration. */
function plate(game) {
  const { done, total } = game.progress ?? { done: 0, total: 1 },
    part = total ? done / total : 0;
  return drawing(
    { p: game.play, f: game.family, part: Math.round(part * 60), s: game.state, h: game.host.mark },
    () => {
      const water = [
        s("rect", { class: "plate-sky", width: 220, height: 150 }),
        s("rect", { class: "sc-water", y: 62, width: 220, height: 88 }),
        s("path", { class: "sc-pen", d: "M0 62H220" }),
        s("path", {
          class: "sc-ripple away",
          d: "M14 80q10 -2 20 0t20 0M150 74q9 -2 18 0t18 0M20 134q12 -3 24 0t24 0M130 140q12 -3 24 0t24 0",
        }),
      ];
      let art;
      if (game.play === "relay") {
        const y = 126 - 84 * part;
        art = [
          s("path", {
            class: "plate-tide",
            d: `M0 126H50C58 126 58 ${(126 + y) / 2} 68 ${(126 + y) / 2}H118C126 ${(126 + y) / 2} 126 ${y} 136 ${y}H220V150H0Z`,
          }),
          s("path", {
            class: "record-line",
            d: `M0 126H50C58 126 58 ${(126 + y) / 2} 68 ${(126 + y) / 2}H118C126 ${(126 + y) / 2} 126 ${y} 136 ${y}H220`,
          }),
          s("path", { class: "record-goal", d: "M0 30H220" }),
          s("g", { transform: `translate(134 ${y - 41}) scale(.72)` }, birdShape(game.host)),
        ];
      } else if (game.play === "duel") {
        art =
          game.state === "done"
            ? s("g", { transform: "translate(34 12) scale(.66)" }, swanShape())
            : [
                [16, 60, 0.3],
                [70, 74, 0.38],
                [132, 58, 0.28],
              ].map(([x, y, k]) => s("g", { transform: `translate(${x} ${y - 20}) scale(${k})` }, swanShape("white")));
      } else {
        art = [0, 1, 2].map((i) =>
          s(
            "g",
            {},
            s("path", { class: "lane", d: `M12 ${86 + i * 22}H206` }),
            s(
              "g",
              { transform: `translate(${[128, 92, 60][i]} ${48 + i * 22}) scale(.62)` },
              birdShape({ mark: { hue: [210, 85, 330][i], shape: [2, 1, 2][i] } }),
            ),
          ),
        );
      }
      return s(
        "svg",
        { class: "plate", viewBox: "0 0 220 150", preserveAspectRatio: "xMidYMid slice", "aria-hidden": true },
        water,
        art,
      );
    },
  );
}

function state(game) {
  if (game.play === "relay")
    return game.progress?.done > 0
      ? `The record is ${num(game.record)}, the goal ${num(game.target)}${game.measure ? " " + game.measure : ""}`
      : `Nobody has moved the record yet. The goal is ${num(game.target)}${game.measure ? " " + game.measure : ""}`;
  if (game.play === "duel")
    return game.progress?.done > 0 ? "Settled" : game.state === "done" ? "Nobody settled it" : "It stands so far";
  if (game.play === "field") return game.state === "done" ? "Finished" : "A new draw every round";
  return `${share(game.progress.done, game.progress.total)}% clear`;
}

export const kindLine = (game) =>
  h(
    "p",
    { class: "kind" },
    h("strong", {}, PLAY[game.play]?.name ?? "Problem"),
    game.cause && [" for ", game.cause.toLowerCase()],
    game.joined && !["done", "stopped"].includes(game.state) && h("span", { class: "joined" }, "You're in"),
  );

function card(game) {
  const art =
    game.play === "sweep"
      ? lakeMap(
          {
            states: "d".repeat(Math.round((60 * share(game.progress.done, game.progress.total)) / 100)).padEnd(60, "."),
          },
          "card " + game.ref,
          { small: true },
        )
      : plate(game);
  return h(
    "li",
    { class: `card is-${game.state}`, key: game.ref },
    h("div", { class: "card-art" }, art),
    h(
      "div",
      { class: "card-words" },
      kindLine(game),
      h(
        "h3",
        {},
        h("a", { class: "cover", href: `#/problems/${encodeURIComponent(game.ref)}` }, h("bdi", {}, game.title)),
      ),
      h("p", {}, state(game), ". ", h("span", { class: "muted" }, timing(game), ".")),
      h(
        "p",
        { class: "muted" },
        "From ",
        who(game.host),
        `. ${game.people ? many(game.people, "person", "people") + " in it." : "Nobody in it yet."}`,
      ),
    ),
  );
}

function featured(game) {
  const { value } = get(`/api/games/${encodeURIComponent(game.ref)}`),
    { done, total } = game.progress;
  return h(
    "article",
    { class: "featured" },
    h(
      "div",
      { class: "featured-art" },
      lakeMap(
        value?.map?.states ? value.map : { states: "d".repeat(done).padEnd(Math.min(total, 4000), ".") },
        "featured " + game.ref,
        { small: true },
      ),
    ),
    h(
      "div",
      { class: "featured-words" },
      kindLine(game),
      h("h2", {}, h("bdi", {}, game.title)),
      h(
        "p",
        {},
        value?.about
          ? value.about
              .split(/(?<=[.!?])\s/)
              .slice(0, 2)
              .join(" ")
          : "Many hands check every patch. Same pay for every checked patch.",
      ),
      h(
        "div",
        { class: "job-bar" },
        bar(done, total, "Clear so far"),
        h("span", { class: "figure" }, `${num(done)} of ${num(total)}`),
      ),
      h("p", { class: "muted" }, game.pay_text, ". ", timing(game), "."),
      h(
        "div",
        { class: "row" },
        link(game.joined ? "See the lake" : "Help clear it", `problems/${encodeURIComponent(game.ref)}`, {
          kind: "btn main",
        }),
        h("span", { class: "muted" }, "From ", who(game.host)),
      ),
    ),
  );
}

const KINDS = [
  ["all", "Everything"],
  ["sweep", "Frontier"],
  ["relay", "Record run"],
  ["duel", "Break it"],
  ["field", "Level Field"],
];

function list(games) {
  if (!games.length)
    return empty(
      "The lake is quiet",
      "No problems have reached this computer yet. You can work by hand, or post one yourself.",
      link("Post a problem", "problems/new", { kind: "btn main" }),
      h(
        "p",
        { class: "muted" },
        "To see how a busy lake looks, close PopperPad and start it with ",
        h("code", {}, "popperpad play --demo"),
        ". Then programs on your own computer play all the parts.",
      ),
    );
  const form = (app.forms.problems ??= { kind: "all" }),
    order = { closing: 0, open: 1, soon: 2, stopped: 4, done: 3 };
  const sorted = [...games].sort((a, b) => order[a.state] - order[b.state] || b.joined - a.joined);
  const lead =
    form.kind === "all" || form.kind === "sweep"
      ? sorted.find((game) => game.play === "sweep" && ["open", "closing"].includes(game.state))
      : null;
  const shown = sorted.filter((game) => game !== lead && (form.kind === "all" || game.play === form.kind));
  const now = shown.filter((game) => order[game.state] < 3),
    past = shown.filter((game) => order[game.state] >= 3);
  return [
    h(
      "div",
      { class: "filter", role: "group", "aria-label": "Show" },
      KINDS.map(([kind, label]) =>
        h(
          "button",
          {
            type: "button",
            "aria-pressed": form.kind === kind ? "true" : "false",
            onclick: () => {
              form.kind = kind;
              repaint();
            },
          },
          label,
        ),
      ),
    ),
    form.kind !== "all" && h("p", { class: "muted filter-line" }, PLAY[form.kind].line),
    lead && featured(lead),
    now.length > 0 && h("ul", { class: "cards" }, now.map(card)),
    !lead && !now.length && h("p", { class: "muted" }, "Nothing of this kind is open right now."),
    past.length > 0 && [
      wave(),
      h("h2", { class: "later" }, "Finished and stopped"),
      h("ul", { class: "cards" }, past.map(card)),
    ],
  ];
}

/** Anybody can post without end, so only some problems of people the owner does not know are listed. */
const more = (hidden) =>
  hidden > 0 &&
  h(
    "p",
    { class: "muted" },
    hidden === 1
      ? "One more problem by somebody you don't know is not shown."
      : `${num(hidden)} more problems by people you don't know are not shown.`,
  );

export function problems() {
  return [
    view({
      title: "Problems",
      lead: "Claims nobody has settled, and records nobody has beaten. Pick one that bothers you, or one for your AI agent.",
      kids: h("div", { class: "row slot-row" }, link("Post a problem", "problems/new", { kind: "btn plain" })),
    }),
    h(
      "div",
      { class: "wide" },
      h(
        "ul",
        { class: "hands" },
        h(
          "li",
          {},
          h("h2", {}, h("a", { class: "cover", href: "#/puzzle" }, "By hand")),
          h("p", {}, "Small puzzles that need a person, not a processor. About 2 minutes."),
        ),
        h(
          "li",
          {},
          h("h2", {}, h("a", { class: "cover", href: "#/puzzle/look" }, "Second Look")),
          h("p", {}, "Five results, some of them wrong. Say how sure you are. About 5 minutes."),
        ),
      ),
      ready("/api/games", ({ games, hidden }) => [list(games ?? []), more(hidden)]),
    ),
  ];
}
