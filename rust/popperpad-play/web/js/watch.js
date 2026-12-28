// Keeping time for somebody else's problem: a witness notes what arrives before a round closes.
import { h } from "./dom.js";
import { act, post, refresh, toast } from "./app.js";
import { who } from "./art.js";
import { button, link } from "./ui.js";

const answer = (game, yes) => () =>
  act("watch", async () => {
    const got = await post(`/api/games/${encodeURIComponent(game.ref)}/watch`, { yes });
    toast(got.say);
    await refresh("/api/games");
  });

/** A stranger asks this computer to be a witness. People the owner knows need not ask. */
export function keepTime(game, { named = false } = {}) {
  if (game.watch === true)
    return (
      game.stranger &&
      h(
        "p",
        { class: "muted" },
        "Your computer keeps time for this one. ",
        button("Stop", answer(game, false), { kind: "link", busy: "watch" }),
      )
    );
  if (game.watch !== false) return null;
  return h(
    "div",
    { class: "note keep-time" },
    h("h2", {}, who(game.host), " asks your computer to keep time"),
    h(
      "p",
      {},
      named && ["In ", link(h("bdi", {}, game.title), `problems/${encodeURIComponent(game.ref)}`), ". "],
      "It would note which sealed answers arrive before a round closes, and nothing else. It can't read them, and it needs to be on when a round ends.",
    ),
    h("div", { class: "row" }, button("Yes, keep time", answer(game, true), { kind: "plain", busy: "watch" })),
  );
}
