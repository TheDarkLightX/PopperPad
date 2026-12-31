// Inviting somebody, and saying yes to an invitation.
import { h } from "./dom.js";
import { act, app, get, post, refresh, repaint, say, toast } from "./app.js";
import { who } from "./art.js";
import { button, copy, field, fold } from "./ui.js";
import { ago, when } from "./words.js";

const places = () => get("/api/people").value?.meeting;
/** A link only names places the owner chose, not ones that somebody else spoke of. */
const hasPlace = (it) => Boolean(it.here || it.relays.some((row) => row.chosen));
const plain = (address) => address.replace(/^http:\/\//, "");

const change = (path, body) => async () => {
  const got = await post(`/api/people/${path}`, body);
  await refresh("/api/people");
  return got;
};

/** Two computers need a place where both leave and pick up their lines. Without one there is no link to make. */
function whereToMeet(f, make) {
  const open = (work) => () =>
    act("invite", async () => {
      f.wrong = null;
      try {
        await work();
        f.homeless = false;
        await make();
      } catch (error) {
        f.wrong = error.message;
      }
    });
  const side = (name, label, line) =>
    h(
      "label",
      { class: "pick" },
      h("input", {
        type: "radio",
        name: "where",
        value: name,
        checked: f.where === name,
        onchange: () => {
          f.where = name;
          f.wrong = null;
          repaint();
        },
      }),
      h("span", {}, h("strong", {}, label + ". "), line),
    );
  return [
    h(
      "fieldset",
      { class: "plays" },
      h("legend", {}, "First, your computers need a place to meet."),
      side("here", "We're in the same place", "On one network, like at home or at school."),
      side("there", "Somebody gave me an address", "For friends who are far away."),
    ),
    f.where === "here" && [
      h(
        "p",
        {},
        "Then this computer can be the meeting place. Others on this network can reach PopperPad here, through one port and nothing else. Its address becomes part of your public record. It is open while PopperPad runs, also next time, and you can close it.",
      ),
      h(
        "div",
        { class: "row" },
        button("Open it and make a link", open(change("meet", { on: true })), { kind: "main", busy: "invite" }),
      ),
    ],
    f.where === "there" && [
      field(
        "The address",
        h("input", {
          type: "text",
          id: "place",
          spellcheck: "false",
          autocapitalize: "off",
          autocomplete: "off",
          placeholder: "lake.example:4747",
          value: f.place ?? "",
          oninput: (event) => {
            f.place = event.target.value;
          },
        }),
        { id: "place", hint: "Anybody can run a meeting place. It passes lines on, and nobody has to trust it." },
      ),
      h(
        "div",
        { class: "row" },
        button(
          "Save it and make a link",
          () => {
            if (f.place?.trim()) return open(change("relay", { address: f.place.trim() }))();
            f.wrong = "Write the address first.";
            repaint();
          },
          { kind: "main", busy: "invite" },
        ),
      ),
    ],
    f.wrong && h("p", { class: "wrong", role: "alert" }, f.wrong),
  ];
}

/** One more place, so that the people on it are reached too when the first is gone. */
function another() {
  const f = (app.forms.place ??= { text: "" });
  const add = () =>
    act("place", async () => {
      f.wrong = null;
      try {
        toast((await change("relay", { address: f.text.trim() })()).say);
        delete app.forms.place;
      } catch (error) {
        if (error.code !== "address") throw error;
        f.wrong = error.message;
      }
    });
  return h(
    "form",
    {
      novalidate: true,
      onsubmit: (event) => {
        event.preventDefault();
        void add();
      },
    },
    field(
      "Another one",
      h("input", {
        type: "text",
        id: "another-place",
        spellcheck: "false",
        autocapitalize: "off",
        autocomplete: "off",
        placeholder: "lake.example:4747",
        value: f.text,
        oninput: (event) => {
          f.text = event.target.value;
        },
      }),
      { id: "another-place" },
    ),
    f.wrong && h("p", { class: "wrong", role: "alert" }, f.wrong),
    h("div", { class: "row" }, button("Add it", add, { kind: "plain", busy: "place" })),
  );
}

/** Every place this computer meets others at, with a way to close or leave each. */
export function meetingPlaces() {
  const it = places();
  if (!it || (!it.here && !it.relays.length)) return null;
  const say = (key, path, body) => () => act(key, async () => toast((await change(path, body)()).say));
  const more = fold("places", "Meeting places", () =>
    h(
      "div",
      {},
      h(
        "ul",
        { class: "plain-list places" },
        it.here &&
          h(
            "li",
            { key: "here" },
            h("span", {}, "This computer, at ", h("code", {}, plain(it.here))),
            button("Close it", say("meet", "meet", { on: false }), { kind: "link", busy: "meet" }),
          ),
        it.relays
          .filter((row) => row.address !== it.here)
          .map((row) =>
            h(
              "li",
              { key: row.address },
              h(
                "span",
                {},
                h("code", {}, plain(row.address)),
                h(
                  "span",
                  { class: "muted" },
                  row.fails > 0
                    ? ` doesn't answer${row.seen ? `. Last met ${ago(row.seen)}` : " yet"}`
                    : row.seen
                      ? ` last met ${ago(row.seen)}`
                      : " not tried yet",
                ),
              ),
              button("Take it off", say("drop " + row.address, "relay", { drop: row.address }), {
                kind: "link",
                busy: "drop " + row.address,
                name: `Take ${plain(row.address)} off`,
              }),
            ),
          ),
      ),
      another(),
    ),
  );
  return [h("div", { class: "row after" }, more.button), more.body];
}

export function invite() {
  const f = (app.forms.invite ??= {}),
    it = places();
  const make = async () => {
    try {
      Object.assign(f, await post("/api/people/invite", {}));
      say("Your invitation is ready.");
    } catch (error) {
      if (error.code === "gone" || error.status === 401) throw error;
      const known = await refresh("/api/people").then(places);
      if (known && hasPlace(known)) throw error;
      f.homeless = true; // the last meeting place went away while this page was open
    }
  };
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
  const homeless = f.homeless || (it && !hasPlace(it));
  return h(
    "div",
    { class: "note" },
    h("h3", {}, "Invite somebody"),
    h(
      "p",
      {},
      "One link, for one person. Send it however you like. Nothing is taken from your contacts, and nobody is paid for inviting.",
    ),
    f.link
      ? [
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
            button("Another link", () => act("invite", make), { kind: "bare", busy: "invite" }),
          ),
          f.until && h("p", { class: "muted" }, `It works once, until ${when(f.until)}.`),
        ]
      : homeless
        ? whereToMeet(f, make)
        : h(
            "div",
            { class: "row" },
            button("Make a link", () => act("invite", make), { kind: "main", busy: "invite" }),
          ),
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
