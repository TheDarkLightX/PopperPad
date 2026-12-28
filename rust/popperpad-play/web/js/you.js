// You: what have I done, what are my rules, and how do I leave.
import { h, store } from "./dom.js";
import { act, app, get, go, loadHome, post, refresh, repaint, say, toast } from "./app.js";
import { mark, swan } from "./art.js";
import { bar, button, field, fold, link, quiet, ready, section, view, wave } from "./ui.js";
import { weeksGrid } from "./charts.js";
import { gentle, limitsForm } from "./limits.js";
import { plip } from "./sound.js";
import { ago, hour, many, now, num, when } from "./words.js";

export function you(parts) {
  if (parts?.[0] === "words") return words();
  if (parts?.[0] === "restore") return restore();
  const { value } = get("/api/you");
  return value ? page(value) : [view({ title: "You" }), h("div", { class: "wide" }, ready("/api/you", page))];
}

/* ---- the page ---- */

function page(told) {
  const it = {
    experience: [],
    finds: [],
    record: [],
    weeks: [],
    computers: [],
    limits: app.home.helper.limits,
    ...told,
  };
  const { me } = it,
    about = it.about ?? {},
    naming = fold("name", "Change your name", () => rename(me));
  return [
    view({
      title: h("bdi", {}, me.name),
      scene: { mood: "waiting" },
      kids: h(
        "div",
        { class: "slot-under" },
        h("p", {}, "This name is made up. Change it, or keep it. Nobody needs to know who you are."),
        h("p", {}, naming.button),
        naming.body,
      ),
    }),
    h(
      "div",
      { class: "spread" },
      h("div", {}, experience(it), finds(it.finds), record(it.record)),
      h(
        "div",
        {},
        h("div", { class: "portrait" }, mark(me, "large")),
        weeks(it),
        backup(me),
        key(it.strict),
        limits(it.limits),
      ),
    ),
    h(
      "div",
      { class: "wide" },
      wave(),
      h(
        "div",
        { class: "spread even flush" },
        h("div", {}, looks()),
        h("div", {}, computers(it.computers), details(about)),
      ),
      remove(about),
    ),
  ];
}

function rename(me) {
  const f = (app.forms.name ??= { text: me.name });
  const save = () => {
    if (!f.text.trim()) {
      f.wrong = "A name needs at least one letter.";
      repaint();
      return;
    }
    void act("name", async () => {
      await post("/api/you", { name: f.text.trim() });
      delete app.forms.name;
      app.open.delete("name");
      await Promise.all([refresh("/api/you"), loadHome()]);
      toast("Others will see your new name.");
    });
  };
  return h(
    "form",
    {
      class: "row name-form",
      novalidate: true,
      onsubmit: (event) => {
        event.preventDefault();
        save();
      },
    },
    h("label", { for: "name", class: "unseen" }, "Your name"),
    h("input", {
      type: "text",
      id: "name",
      maxlength: 40,
      value: f.text,
      oninput: (event) => {
        f.text = event.target.value;
      },
    }),
    button("Save", save, { kind: "main", busy: "name" }),
    f.wrong && h("p", { class: "wrong", role: "alert" }, f.wrong),
  );
}

function experience(it) {
  const { me } = it;
  return section(
    "Experience",
    { side: h("strong", {}, me.level_name) },
    h(
      "p",
      { class: "about" },
      "What you have done, for you to look back on. It opens harder tools. It never buys pay, turns or odds.",
    ),
    it.experience.length
      ? [
          h(
            "div",
            { class: "job-bar" },
            bar(me.xp, me.xp_next, "Until the next level"),
            h("span", { class: "figure" }, `${num(me.xp)} of ${num(me.xp_next)}`),
          ),
          h(
            "ul",
            { class: "done-list" },
            it.experience.map((item) =>
              h(
                "li",
                { key: item.id, class: item.have ? "" : "not-yet" },
                h("h3", {}, item.title),
                h("p", {}, item.text),
                h(
                  "p",
                  { class: "muted" },
                  item.have
                    ? `${num(item.have)} so far. The next mark is at ${num(item.next)}.`
                    : "Still ahead of you.",
                ),
              ),
            ),
          ),
        ]
      : h(
          "div",
          { class: "note" },
          h("p", {}, "Nothing yet, and nothing to catch up on. The first thing you do will show up here."),
          h("div", { class: "row" }, link("Try a puzzle", "puzzle", { kind: "btn main" })),
        ),
  );
}

function finds(items) {
  return section(
    "Finds",
    {},
    items.length
      ? h(
          "ul",
          { class: "finds" },
          items.map((item) =>
            h(
              "li",
              { class: "find-card", key: item.ref },
              swan("black"),
              h(
                "div",
                {},
                h("h3", {}, item.title),
                h("p", {}, item.text),
                h(
                  "p",
                  { class: "muted" },
                  `Found ${when(item.at)}. This one is yours for good. `,
                  link("See it", item.claim ? `library/${item.claim}` : `problems/${item.ref}`),
                ),
              ),
            ),
          ),
        )
      : h(
          "div",
          { class: "find-none" },
          swan("wanted"),
          h("p", {}, "No black swan yet. Most people never see one, and the looking counts."),
        ),
  );
}

const record = (rows) =>
  section(
    "Track record",
    {},
    h("p", { class: "about" }, "What others can check about you. Each of them works it out again from signed records."),
    rows.length
      ? h(
          "table",
          { class: "board wide-table" },
          h(
            "thead",
            {},
            h(
              "tr",
              {},
              ["Kind of work", "Kept", "Missed", "Faults", "Asked by"].map((name) => h("th", { scope: "col" }, name)),
            ),
          ),
          h(
            "tbody",
            {},
            rows.map((row) =>
              h(
                "tr",
                { key: row.skill },
                h("th", { scope: "row" }, row.skill),
                h("td", {}, num(row.kept)),
                h("td", {}, num(row.missed)),
                h("td", {}, num(row.faults)),
                h("td", {}, `${num(row.known)} known`, row.unknown ? `, ${num(row.unknown)} not` : ""),
              ),
            ),
          ),
        )
      : quiet("Empty. It fills when you help somebody."),
  );

const weeks = (it) =>
  section(
    "Weeks you helped",
    { side: h("strong", { class: "count" }, num(it.me.weeks)) },
    weeksGrid(it.weeks),
    h(
      "p",
      { class: "muted" },
      it.me.weeks ? "It only ever goes up. A week away costs nothing." : "The last 26 weeks. It only ever goes up.",
    ),
  );

const backup = (me) =>
  section(
    "Backup",
    {},
    h(
      "div",
      { class: "note" },
      me.backed_up
        ? h("p", {}, "You have your twelve words. Keep the paper somewhere dry.")
        : [
            h("p", { class: "big-line" }, "If this computer breaks, your record goes with it."),
            h("p", {}, "Nobody can reset it for you, us included. Twelve words on paper bring it back."),
          ],
      h(
        "div",
        { class: "row" },
        link(me.backed_up ? "Show them again" : "Write them down", "you/words", {
          kind: me.backed_up ? "btn plain" : "btn main",
        }),
        link("I have words from another computer", "you/restore"),
      ),
    ),
  );

/** For the day when somebody learns to forge the everyday signature. Until then it would only turn people away. */
function key(strict) {
  if (typeof strict !== "boolean") return null; // an older program doesn't know it
  const flip = () =>
    act("strict", async () => {
      const got = await post("/api/you/strict", { on: !strict });
      if (got.say) toast(got.say);
      await refresh("/api/you");
    });
  return section(
    "Your key",
    {},
    h(
      "button",
      {
        type: "button",
        role: "switch",
        class: "switch small",
        "aria-checked": strict ? "true" : "false",
        "aria-labelledby": "strict-name",
        "aria-describedby": "strict-help",
        "aria-busy": app.busy.has("strict") ? true : null,
        onclick: flip,
      },
      h("span", { class: "switch-track" }, h("span", { class: "switch-knob" })),
      h("span", { class: "switch-word", id: "strict-name" }, "Ask for the second signature"),
    ),
    h(
      "p",
      { class: "muted", id: "strict-help" },
      "Every name here has two signatures: one for daily use and one that a quantum computer could not forge either. Switch this on if the first one is ever broken: your computer then believes only what the second one covers.",
    ),
  );
}

function limits(value) {
  const change = fold("limits", "Change", () =>
    limitsForm(() => {
      app.open.delete("limits");
      void refresh("/api/you");
      repaint();
    }),
  );
  return section(
    "Your limits",
    { side: change.button },
    h(
      "p",
      {},
      gentle(value, app.home.helper)
        ? "One core, at most a quarter of the time"
        : `${value.cores} of ${many(value.max_cores, "core")}, at most ${value.share}% of the time`,
      app.home.helper.blind === "heat" ? "" : `. Stops at ${value.celsius} °C`,
      value.battery || app.home.helper.blind === "power"
        ? ""
        : `${app.home.helper.blind === "heat" ? ". Stops" : " and"} on battery`,
      ". ",
      value.quiet ? `Quiet from ${hour(value.quiet[0])} to ${hour(value.quiet[1])}.` : "No quiet hours.",
    ),
    change.body,
  );
}

const pickOne = (label, name, now, options, set) =>
  h(
    "fieldset",
    { class: "pick-row" },
    h("legend", {}, label),
    options.map(([value, text]) =>
      h(
        "label",
        {},
        h("input", {
          type: "radio",
          name,
          value,
          checked: value === now,
          onchange: () => {
            set(value);
            dispatchEvent(new Event("pp-look"));
            repaint();
          },
        }),
        h("span", {}, text),
      ),
    ),
  );

const looks = () =>
  section(
    "How it looks and sounds",
    {},
    pickOne(
      "Light",
      "theme",
      store.get("theme") ?? "auto",
      [
        ["auto", "Like my system"],
        ["morning", "Morning"],
        ["night", "Night on the lake"],
      ],
      (v) => store.set("theme", v === "auto" ? null : v),
    ),
    pickOne(
      "Movement",
      "motion",
      store.get("motion") ?? "moving",
      [
        ["moving", "A little"],
        ["still", "None"],
      ],
      (v) => store.set("motion", v === "moving" ? null : v),
    ),
    pickOne(
      "Sound",
      "sound",
      store.get("sound") ?? "off",
      [
        ["off", "None"],
        ["on", "A drop of water when something is checked"],
      ],
      (v) => {
        store.set("sound", v === "off" ? null : v);
        plip();
      },
    ),
    pickOne(
      "Opening page",
      "opening",
      store.get("opening") ?? "home",
      [
        ["home", "Home"],
        ["problems", "Problems"],
      ],
      (v) => store.set("opening", v === "home" ? null : v),
    ),
  );

const computers = (rows) =>
  section(
    "Your computers",
    {},
    h(
      "ul",
      { class: "plain-list" },
      rows.map((row) =>
        h(
          "li",
          { key: row.id },
          h("strong", {}, row.name),
          h("span", { class: "muted" }, row.this ? "you are here" : `last here ${ago(row.last_seen)}`),
        ),
      ),
    ),
  );

const details = (about) =>
  h(
    "details",
    { class: "source" },
    h("summary", {}, "Details for experts"),
    h(
      "dl",
      { class: "facts" },
      [
        ["Version", about.version],
        ["Folder", about.folder],
        ["Address", about.address],
        ["Your name in full", about.key],
      ]
        .filter(([, value]) => value)
        .map(([name, value]) => h("div", {}, h("dt", {}, name), h("dd", {}, h("code", {}, value)))),
    ),
  );

function remove(about) {
  const f = (app.forms.remove ??= { typed: "" });
  const sure = () =>
    act("remove", async () => {
      try {
        const got = await post("/api/you/remove", { sure: true });
        f.gone = got.say;
      } catch (error) {
        if (error.status !== 404) throw error;
        f.gone = `This version can't remove itself from here. Close PopperPad, then delete ${about.folder ? `the folder ${about.folder}` : "its folder"}.`;
      }
    });
  const more = fold("remove", "Remove PopperPad from this computer", () =>
    h(
      "div",
      { class: "note" },
      f.gone
        ? h("p", {}, f.gone)
        : [
            h(
              "p",
              {},
              "This stops all work and deletes the folder ",
              h("code", {}, about.folder ?? "PopperPad keeps on this computer"),
              ": your record, your library, files you keep for others, and these settings.",
            ),
            h(
              "p",
              {},
              "It does not delete what others already have. Answers you signed stay with them. ",
              app.home.me.backed_up
                ? "Your twelve words can bring your record back later."
                : "You have not written down your twelve words, so your record can't come back.",
            ),
            field(
              "Type REMOVE to go on",
              h("input", {
                type: "text",
                id: "sure",
                autocomplete: "off",
                value: f.typed,
                oninput: (event) => {
                  f.typed = event.target.value;
                  repaint();
                },
              }),
              { id: "sure" },
            ),
            h(
              "div",
              { class: "row" },
              button("Remove it", sure, {
                kind: "plain",
                busy: "remove",
                disabled: f.typed.trim().toUpperCase() !== "REMOVE",
              }),
            ),
          ],
    ),
  );
  return h("div", { class: "part remove" }, more.button, more.body);
}

/* ---- twelve words ---- */

const split = (text) =>
  text
    .toLowerCase()
    .split(/[^a-z]+/)
    .filter(Boolean);

function words() {
  const f = (app.forms.words ??= { step: "why", typed: ["", "", ""] });
  const top = (title, lead) => view({ title, lead, scene: { mood: "off" } });
  const show = () =>
    act("words", async () => {
      f.words = (await post("/api/you/words", {})).words;
      f.step = "see";
      f.ask = [...Array(f.words.length).keys()]
        .sort(() => Math.random() - 0.5)
        .slice(0, 3)
        .sort((a, b) => a - b);
      say("Your twelve words are on the page.");
    });
  const leave = () => {
      delete app.forms.words;
      go("you");
    },
    later = (days) => () => {
      store.set("words-later", String(Math.round(now()) + days * 86400));
      delete app.forms.words;
      go("home");
    };
  if (f.step === "why") {
    return [
      top("If this computer breaks, your record goes with it."),
      h(
        "div",
        { class: "narrow" },
        h(
          "div",
          { class: "part" },
          h(
            "p",
            { class: "about" },
            "Nobody can reset it for you, us included. Twelve words on paper bring it back. About 2 minutes.",
          ),
          h(
            "p",
            { class: "about" },
            "Anyone who has the words can be you. So write them on paper, and make sure nobody is looking over your shoulder.",
          ),
          h(
            "div",
            { class: "row after" },
            button("Show my twelve words", show, { kind: "main", busy: "words" }),
            button("Remind me next week", later(7), { kind: "plain" }),
            button("I don't mind losing it", later(36500), { kind: "bare" }),
          ),
        ),
      ),
    ];
  }
  if (f.step === "see") {
    return [
      top("Your twelve words", "Write them down in this order. The first four letters of each are enough."),
      h(
        "div",
        { class: "narrow" },
        h(
          "ol",
          { class: "words" },
          f.words.map((word) => h("li", {}, word)),
        ),
        h(
          "div",
          { class: "row after" },
          button(
            "I wrote them down",
            () => {
              f.step = "check";
              repaint();
            },
            { kind: "main" },
          ),
          button("Print them", () => print(), { kind: "plain" }),
        ),
      ),
    ];
  }
  const check = () => {
    const wrong = f.ask.findIndex(
      (at, i) =>
        !f.words[at].startsWith(f.typed[i].trim().toLowerCase().slice(0, Math.max(4, f.typed[i].trim().length))) ||
        f.typed[i].trim().length < Math.min(4, f.words[at].length),
    );
    if (wrong >= 0) {
      f.wrong = `Word ${f.ask[wrong] + 1} doesn't match. Look at your paper again.`;
      repaint();
      return;
    }
    void act("words", async () => {
      await post("/api/you/words", { done: true });
      await Promise.all([loadHome(), refresh("/api/you")]);
      toast("Good. Your record can come back now.");
      leave();
    });
  };
  return [
    top("Check your paper", "Three of the twelve, to be sure. You can paste them."),
    h(
      "form",
      {
        class: "narrow",
        novalidate: true,
        onsubmit: (event) => {
          event.preventDefault();
          check();
        },
      },
      h(
        "div",
        { class: "fields part" },
        f.ask.map((at, i) =>
          field(
            `Word ${at + 1}`,
            h("input", {
              type: "text",
              id: `w${at}`,
              autocomplete: "off",
              autocapitalize: "none",
              spellcheck: "false",
              value: f.typed[i],
              oninput: (event) => {
                f.typed[i] = event.target.value;
              },
            }),
            { id: `w${at}` },
          ),
        ),
      ),
      f.wrong && h("p", { class: "wrong", role: "alert" }, f.wrong),
      h(
        "div",
        { class: "row after" },
        h("button", { type: "submit", class: "btn main" }, "That's them"),
        button(
          "Show the words again",
          () => {
            f.step = "see";
            f.wrong = null;
            repaint();
          },
          { kind: "bare" },
        ),
      ),
    ),
  ];
}

function restore() {
  const f = (app.forms.restore ??= { text: "" });
  const send = () => {
    const list = split(f.text);
    if (list.length !== 12) {
      f.wrong = `That is ${many(list.length, "word")}. We need all twelve, in order.`;
      repaint();
      return;
    }
    void act("restore", async () => {
      try {
        f.told = (await post("/api/you/restore", { words: list.join(" ") }, 120)).say;
        f.text = "";
        f.wrong = null;
        await Promise.all([loadHome(), refresh("/api/you")]);
      } catch (error) {
        f.wrong = [error.message, error.act].filter(Boolean).join(" ");
      }
    });
  };
  return [
    view({
      title: "Bring your record back",
      lead: "Type or paste the twelve words from your paper.",
      scene: { mood: "off" },
    }),
    h(
      "form",
      {
        class: "narrow",
        novalidate: true,
        onsubmit: (event) => {
          event.preventDefault();
          send();
        },
      },
      f.told
        ? h(
            "div",
            { class: "note part", role: "status" },
            h("p", { class: "big-line" }, f.told),
            h("div", { class: "row" }, link("Go to your page", "you", { kind: "btn main" })),
          )
        : [
            h(
              "div",
              { class: "part" },
              field(
                "Your twelve words",
                h("textarea", {
                  id: "restore",
                  rows: 3,
                  autocapitalize: "none",
                  spellcheck: "false",
                  autocomplete: "off",
                  value: f.text,
                  "aria-invalid": f.wrong ? "true" : null,
                  oninput: (event) => {
                    f.text = event.target.value;
                  },
                }),
                { id: "restore", hint: "With spaces between them. Capitals don't matter." },
              ),
            ),
            f.wrong && h("p", { class: "wrong", role: "alert" }, f.wrong),
            h(
              "div",
              { class: "row after" },
              h("button", { type: "submit", class: "btn main" }, "Bring it back"),
              link("Never mind", "you", { kind: "btn bare" }),
            ),
            h(
              "p",
              { class: "muted after" },
              "The words bring back who you are, not a copy of everything. Your friends' computers fill in the rest, and new promises wait until you say the list is complete.",
            ),
          ],
    ),
  ];
}
