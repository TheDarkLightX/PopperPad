// The first minute: catch a mistake, say yes or no to helping, see the first job done.
import { h, store } from "./dom.js";
import { act, app, get, go, helper, post, refresh, repaint } from "./app.js";
import { call } from "./api.js";
import { who } from "./art.js";
import { button, view } from "./ui.js";
import { anyway } from "./home.js";
import { draft, outgoing, protections, rules } from "./limits.js";

/** Remembered for this person, so that somebody new on the same computer gets a first minute too. */
const begun = () => store.set("begun", app.home.me.id);

const turn = (step) => () => {
  app.first = step;
  repaint();
};

/** Where a new helper starts: an open problem with patches left, and one with a real good cause before practice. */
function beginning() {
  const fit = (get("/api/games").value?.games ?? []).filter(
    (game) =>
      game.play === "sweep" &&
      game.piece &&
      !game.host.me &&
      ["open", "closing", "soon"].includes(game.state) &&
      game.progress.done < game.progress.total,
  );
  return fit.find((game) => game.cause && game.cause !== "Practice") ?? fit[0];
}

/** Work for a helper comes when a round opens. Until then it can check again what others say, which takes a moment. */
async function begin(game) {
  if (game && !game.joined) await post(`/api/games/${encodeURIComponent(game.ref)}/join`, { shards: 4 });
  await refresh("/api/games");
  const { items } = await call("/api/library?query=");
  const claim = items?.find((item) => item.checks > 0 && item.state !== "not settled");
  if (!claim) return;
  const told = await post(`/api/library/${encodeURIComponent(claim.ref)}/check`, {}, 120);
  app.checked = { claim, ...told };
  repaint();
}

function catchIt() {
  return view({
    title: "Can you catch a mistake?",
    full: true,
    scene: { mood: "off", fog: 0.7, me: null, white: true },
    kids: h(
      "div",
      { class: "claim-stage" },
      h("p", { class: "claim-lead" }, "Someone claims:"),
      h("p", { class: "claim" }, "3² + 8² = 65"),
      h("p", { class: "muted" }, "3 × 3 is 9. 8 × 8 is 64."),
      h(
        "div",
        { class: "row" },
        button("It's right", turn("missed"), { kind: "even" }),
        button("It's wrong", turn("caught"), { kind: "even" }),
        button(
          "Skip",
          () => {
            begun();
            app.first = false;
            go("home");
          },
          { kind: "bare" },
        ),
      ),
    ),
  });
}

function told(caught) {
  return view({
    title: caught ? "You caught it." : "Look again.",
    full: true,
    scene: { mood: "off", fog: 0.25, me: null, white: true, swan: true },
    kids: h(
      "div",
      { class: "claim-stage" },
      h(
        "p",
        { class: "big-line" },
        caught ? "9 + 64 is 73, not 65." : "9 + 64 is 73, not 65. Easy to miss, and that's the point.",
      ),
      h(
        "p",
        {},
        "That is all PopperPad does: people post claims, and anyone can check them again. Nobody is believed because of who they are.",
      ),
      h(
        "div",
        { class: "row" },
        button("Let my computer help too", turn("consent"), { kind: "main" }),
        button(
          "I'd rather check by hand",
          () => {
            begun();
            app.first = false;
            go("puzzle");
          },
          { kind: "plain" },
        ),
      ),
    ),
  });
}

function consent() {
  const it = app.home.helper;
  if (it.state === "unable" || !it.can_run) return unable();
  const form = draft(it.limits),
    more = rules(form, it),
    game = beginning();
  const row = ([lead, body]) => h("div", {}, h("dt", {}, lead), h("dd", {}, body));
  const yes = async () => {
    begun();
    await helper({ limits: outgoing(form) });
    await helper({ on: true });
    delete app.forms.limits;
    app.first = "done";
    go("home");
    void act("begin", () => begin(game));
  };
  return [
    view({
      title: "Before your computer helps",
      lead: "You can change every line, now or later.",
      scene: { mood: "off" },
    }),
    h(
      "div",
      { class: "narrow consent" },
      h(
        "dl",
        { class: "rules" },
        row([
          "It will",
          h(
            "span",
            {},
            "check small maths jobs that people have posted",
            game && [", starting with ", h("strong", {}, h("bdi", {}, game.title)), " from ", who(game.host)],
            ".",
          ),
        ]),
        row([
          "It only runs",
          "the maths tools that came with PopperPad. Some jobs bring a tiny program in PopperPad's own language. It can count and compare. It cannot open files or use the internet.",
        ]),
        more.map(row),
        row(["It costs", "a little electricity. We'll estimate how much."]),
        row(["Others can see", "the answers you send, a made-up name and your network address."]),
      ),
      protections(it.protections),
      h(
        "p",
        {},
        form.keep_going
          ? "It keeps going when you close this page, because you said so."
          : "It stops when you close this page.",
      ),
      h(
        "div",
        { class: "row even-pair" },
        button("Turn on helping", yes, { kind: "even", busy: "helper" }),
        button(
          "Not now",
          () => {
            begun();
            delete app.forms.limits;
            app.first = false;
            go("home");
          },
          { kind: "even" },
        ),
      ),
    ),
  ];
}

function unable() {
  return view({
    title: "This computer can't run jobs right now.",
    full: true,
    scene: { mood: "unable" },
    lead: [
      app.home.helper.cannot?.say ?? "We can't read its temperature, so we won't risk it.",
      anyway() && " Gently means one core, at most a quarter of the time.",
    ],
    kids: h(
      "div",
      { class: "claim-stage" },
      h("p", {}, "You can still do the part computers are bad at."),
      h(
        "div",
        { class: "row" },
        button(
          "Show me a puzzle",
          () => {
            begun();
            app.first = false;
            go("puzzle");
          },
          { kind: "main" },
        ),
        anyway() &&
          button(
            "Help anyway, gently",
            async () => {
              await helper({ limits: { unwatched: true } });
            },
            { kind: "plain", busy: "helper" },
          ),
        button(
          "Look around",
          () => {
            begun();
            app.first = false;
            go("home");
          },
          { kind: "bare" },
        ),
      ),
    ),
  });
}

export function first() {
  switch (app.first) {
    case "caught":
      return told(true);
    case "missed":
      return told(false);
    case true:
      return catchIt();
    default:
      return consent();
  }
}
