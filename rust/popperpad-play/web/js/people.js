// Inviting somebody, and saying yes to an invitation.
import { h } from "./dom.js";
import { act, app, post, refresh, repaint, say, toast } from "./app.js";
import { who } from "./art.js";
import { button, copy, field } from "./ui.js";
import { when } from "./words.js";

export function invite() {
  const f = (app.forms.invite ??= {});
  const make = () =>
    act("invite", async () => {
      Object.assign(f, await post("/api/people/invite", {}));
      say("Your invitation is ready.");
    });
  const take = async () => {
    if (await copy(f.link)) {
      toast("Copied. Send it however you like.");
      return;
    }
    const box = document.getElementById("invite-link");
    box?.focus();
    box?.select();
    toast("Press Ctrl+C or Cmd+C to copy it.");
  };
  return h(
    "div",
    { class: "note" },
    h("h3", {}, "Invite somebody"),
    h(
      "p",
      {},
      "One link, for one person. Send it however you like. Nothing is taken from your contacts, and nobody is paid for inviting.",
    ),
    !f.link
      ? h("div", { class: "row" }, button("Make a link", make, { kind: "main", busy: "invite" }))
      : [
          field(
            "Your link",
            h("input", {
              type: "text",
              id: "invite-link",
              readonly: true,
              value: f.link,
              onfocus: (event) => event.target.select(),
            }),
            { id: "invite-link" },
          ),
          h(
            "div",
            { class: "row" },
            button("Copy it", take, { kind: "main" }),
            f.until && h("span", { class: "muted" }, `Good until ${when(f.until)}.`),
          ),
        ],
  );
}

export function accept() {
  const f = (app.forms.accept ??= { text: "" });
  const ask = (look) => async () => {
    f.wrong = null;
    if (!f.text.trim()) {
      f.wrong = "Paste the link first.";
      repaint();
      return;
    }
    await act("accept", async () => {
      try {
        const got = await post(
          "/api/people/accept",
          look ? { link: f.text.trim(), look: true } : { link: f.text.trim() },
        );
        if (got.joined === false) {
          f.from = got.who;
          return;
        }
        Object.assign(f, { text: "", from: null });
        const name = (got.who ?? got.person)?.name;
        toast(name ? `You're connected with ${name}.` : (got.say ?? "You're connected."));
        await refresh("/api/people", "/api/swaps");
      } catch (error) {
        f.wrong = error.message;
        f.from = null;
      }
    });
  };
  if (f.from) {
    return h(
      "div",
      { class: "note" },
      h("h3", {}, who(f.from), " invited you. Is that right?"),
      h("p", {}, "If you didn't expect this, say no. Nothing has been sent yet."),
      h(
        "div",
        { class: "row" },
        button("Yes, connect us", ask(false), { kind: "main", busy: "accept" }),
        button(
          "No",
          () => {
            delete app.forms.accept;
            repaint();
          },
          { kind: "plain" },
        ),
      ),
    );
  }
  return h(
    "div",
    { class: "note" },
    h("h3", {}, "Somebody invited you?"),
    field(
      "Paste their link",
      h("input", {
        type: "text",
        id: "accept-link",
        spellcheck: "false",
        autocomplete: "off",
        placeholder: "popperpad://join/...",
        value: f.text,
        "aria-invalid": f.wrong ? "true" : null,
        oninput: (event) => {
          f.text = event.target.value;
        },
      }),
      { id: "accept-link" },
    ),
    f.wrong && h("p", { class: "wrong", role: "alert" }, f.wrong),
    h("div", { class: "row" }, button("Look at it", ask(true), { kind: "plain", busy: "accept" })),
  );
}

/** For Home, while nobody is known yet. */
export const invitation = () =>
  h(
    "section",
    { class: "part", "aria-labelledby": "nobody" },
    h("h2", { id: "nobody" }, "Nobody else is here yet"),
    h("p", { class: "about" }, "PopperPad works between people. One friend is enough to begin."),
    h("div", { class: "twin" }, invite(), accept()),
  );
