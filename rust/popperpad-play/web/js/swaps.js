// Swaps: who can help whom, and who owes whom.
import { h } from "./dom.js";
import { act, app, get, post, refresh, repaint, say, toast } from "./app.js";
import { icon, who } from "./art.js";
import { button, empty, field, fold, number, quiet, ready, section, view, wave } from "./ui.js";
import { circleDrawing, rope } from "./charts.js";
import { picture } from "./picture.js";
import { example, familyFields, readParams } from "./family.js";
import { accept, invite, meetingPlaces } from "./people.js";
import { formOf, sent } from "./answers.js";
import { ago, many, num, now, size, when } from "./words.js";

const MINE = {
  asked: "Waiting for an answer.",
  answered: "Answered. The answer is still on its way to this computer.",
  late: "Nobody answered in time. You owe nothing for it.",
  refused: "They said no. You owe nothing for it.",
  done: "Done, and checked here.",
};
const THEIRS = {
  taken: "You said yes. Your computer works on it while it helps.",
  answered: "You answered. It still has to be checked.",
  late: "This one ran out of time.",
  refused: "You said no.",
  done: "Done. It held.",
};

const send = (key, what, body, told) =>
  act(key, async () => {
    const got = await post(`/api/swaps/${what}`, body);
    toast(got.say ?? told);
    await refresh("/api/swaps");
    return got;
  });

export function swaps(parts) {
  const at = parts?.[0];
  if (at && app.jumped !== "swaps/" + at) {
    app.jumped = "swaps/" + at;
    setTimeout(() => document.getElementById(at)?.scrollIntoView({ block: "start" }), 150);
  }
  return [
    view({ title: "Swaps", lead: "Help somebody now, get help back later. Nobody is in the middle." }),
    h("div", { class: "wide" }, ready("/api/swaps", whole)),
  ];
}

/** Strangers can write without end, so only a few things by each of them are shown. */
const left = (n, one, more) =>
  n > 0 && h("p", { class: "muted" }, `${many(n, one, more)} from people you don't know ${n === 1 ? "is" : "are"} not shown.`);

function whole(told) {
  const it = { people: [], offers: [], orders: [], circles: [], shelf: [], ...told };
  const mine = it.orders.filter((order) => order.to_me && order.state === "asked"),
    asks = it.orders.filter((order) => !order.to_me && !order.mine && order.state === "asked"),
    sent = it.orders.filter((order) => order.mine),
    helping = it.orders.filter((order) => !order.mine && !["asked", "refused"].includes(order.state));
  const circles = it.circles.filter((circle) => ["proposed", "agreed"].includes(circle.state));
  if (!it.people.length && !it.orders.length) {
    return [
      empty(
        "Nobody here yet",
        "Swaps need one other person. A friend, a classmate, a colleague. One link connects the two of you.",
      ),
      h("div", { class: "twin", id: "invite" }, invite(), accept()),
      meetingPlaces(),
      promises(null),
    ];
  }
  return [
    mine.length > 0 &&
      section(
        "Somebody asked you",
        {},
        h(
          "ul",
          { class: "orders" },
          mine.map((order) => h("li", { key: order.ref }, asked(order))),
        ),
      ),
    left(it.hidden, "more request", "more requests"),
    h(
      "div",
      { class: "spread flush" },
      h(
        "div",
        {},
        section(
          "You and your people",
          { side: h("span", { class: "muted" }, many(it.people.length, "person", "people")) },
          it.people.length
            ? h("ul", { class: "people" }, it.people.map(person))
            : quiet("Nobody yet. You're connected once somebody has opened your link."),
          promises(it.people.find((p) => p.owes_me)),
        ),
      ),
      h("div", {}, section("Bring somebody", { id: "invite" }, invite(), accept(), meetingPlaces())),
    ),
    wave(),
    h(
      "div",
      { class: "spread even flush" },
      h(
        "div",
        {},
        section(
          "People are asking",
          {},
          asks.length
            ? h(
                "ul",
                { class: "orders" },
                asks.map((order) => h("li", { key: order.ref }, asked(order))),
              )
            : quiet("Nobody is asking for anything right now."),
          askForm(it.people),
        ),
      ),
      h(
        "div",
        {},
        section(
          "People can help with",
          {},
          it.offers.length
            ? h("ul", { class: "offers" }, it.offers.map(offer))
            : quiet("Nobody has offered anything yet."),
          left(it.hidden_offers, "more offer", "more offers"),
          offerForm(),
        ),
      ),
    ),
    helping.length > 0 && section("You're helping with", {}, h("ul", { class: "sent" }, helping.map(dealRow))),
    sent.length > 0 && section("You asked", {}, h("ul", { class: "sent" }, sent.map(dealRow))),
    section(
      "Circles",
      {},
      h(
        "p",
        { class: "about" },
        "When promises run in a ring, everybody can cross out the same amount and nobody has to do anything.",
      ),
      circles.map(circle),
      left(it.hidden_circles, "more ring", "more rings"),
      !circles.length &&
        h(
          "div",
          { class: "row after" },
          button(
            "Look for a ring with me in it",
            () => send("circle", "circle", {}, "Proposed. It counts when everybody has agreed."),
            { kind: "plain", busy: "circle" },
          ),
        ),
    ),
    shelf(it.shelf, it.people),
    others(it.people),
  ];
}

/** Everybody else whose records have reached this computer. Knowing of somebody is not trusting them. */
function others(known) {
  const ids = new Set(known.map((p) => p.id)),
    rows = (get("/api/people").value?.people ?? []).filter((p) => !p.me && !ids.has(p.id));
  if (!rows.length) return null;
  const more = fold(
    "others",
    `${many(rows.length, "other person", "other people")} on the lake`,
    () =>
      h(
        "ul",
        { class: "plain-list" },
        rows.map((p) =>
          h(
            "li",
            { key: p.id },
            h("span", {}, who(p)),
            p.broken
              ? h("span", { class: "wrong" }, "told two different stories, so nothing after that counts")
              : h("span", { class: "muted" }, `last here ${ago(p.last_seen)}`),
          ),
        ),
      ),
    { kind: "link" },
  );
  return section(
    "Around",
    { id: "around" },
    h("p", { class: "about" }, "Their records have reached this computer. That is all it means."),
    more.button,
    more.body,
  );
}

const promises = (person) =>
  h(
    "div",
    { class: "note promise" },
    h("h3", {}, "What a promise is"),
    h(
      "p",
      {},
      person
        ? [who(person), ` owes you ${num(person.owes_me)} units of computer time. `]
        : "When you help somebody, they owe you units of computer time. ",
      h("strong", {}, "It isn't money."),
      " They can choose not to keep it, and then their track record shows it. You choose how much of anybody's promises you accept.",
    ),
  );

/** What there is to say about somebody's promises, without making a new friend look like a bad one. */
function story(p) {
  const limit = p.trust?.line ?? 0,
    asked = p.kept + p.missed;
  if (!asked && !p.owes_me && !p.i_owe && !limit)
    return "No swaps between you yet. Ask for something small, or offer a hand.";
  return [
    asked ? `Kept ${num(p.kept)} of ${many(asked, "promise")}. ` : "No promise has come due yet. ",
    limit
      ? `You accept up to ${num(limit)} of theirs.`
      : p.owes_me
        ? "You went first: they haven't worked for you yet."
        : p.i_owe
          ? "It's your turn to help."
          : "They haven't worked for you yet, so you'd be going first.",
  ];
}

function person(p) {
  const key = "person " + p.id,
    more = fold(key, "Give, limit or vouch", () => dealings(p));
  const seen = now() - p.last_seen < 180 ? "here now" : `last here ${ago(p.last_seen)}`;
  const why =
    p.why?.length > 1 &&
    fold("why " + p.id, "How it came about", () =>
      h(
        "ul",
        { class: "holds" },
        p.why.map((line) => h("li", {}, line)),
      ),
    );
  return h(
    "li",
    { class: "person", key: p.id },
    h("div", { class: "person-top" }, h("h3", {}, who(p)), h("span", { class: "muted" }, seen)),
    rope(p, app.home.me),
    h("p", { class: "muted" }, story(p), " ", more.button, why && [" ", why.button]),
    why && why.body,
    more.body,
  );
}

function dealings(p) {
  const f = (app.forms["deal " + p.id] ??= {
    amount: 10,
    text: "",
    limit: p.trust?.limit || 100,
    share: p.trust?.share ?? 10,
  });
  return h(
    "div",
    { class: "note" },
    h(
      "div",
      { class: "fields" },
      field("Units to give", number(f, "amount", { min: 1, max: p.owes_me || 1e6 }), { id: "f-amount" }),
      field(
        "A word with it",
        h("input", {
          type: "text",
          id: "f-text",
          maxlength: 140,
          value: f.text,
          oninput: (event) => {
            f.text = event.target.value;
          },
        }),
        { id: "f-text" },
      ),
    ),
    h(
      "div",
      { class: "row" },
      button(
        "Give",
        () => f.amount >= 1 && send("give", "give", { to: p.id, amount: f.amount, text: f.text }, "Given."),
        { kind: "plain", busy: "give" },
      ),
    ),
    h(
      "div",
      { class: "fields" },
      field("Of every 100 units they do for you, accept", number(f, "share", { min: 0, max: 100 }), {
        id: "f-share",
        hint: "So somebody new starts at 0 and goes first.",
      }),
      field("And never more than", number(f, "limit", { min: 0 }), {
        id: "f-limit",
        hint: "What you could lose if they never pay back.",
      }),
    ),
    h(
      "div",
      { class: "row" },
      button(
        "Save the limit",
        () =>
          f.limit >= 0 &&
          f.share >= 0 &&
          f.share <= 100 &&
          send("trust", "trust", { to: p.id, limit: f.limit, share: f.share }, "Saved."),
        { kind: "plain", busy: "trust" },
      ),
      button(
        "Vouch for them",
        () =>
          act("vouch", async () => {
            const got = await post(`/api/people/${p.id}/vouch`, {});
            toast(got.say ?? "Done.");
          }),
        { kind: "bare", busy: "vouch" },
      ),
    ),
    quiet(
      "When you both vouch for each other, a newcomer can share your seat in games until they earn their own. You split your turns with them, so do it for people you know.",
    ),
  );
}

/* ---- asking and answering ---- */

function asked(order) {
  const f = (app.forms["order " + order.ref] ??= { text: "" }),
    more = fold("order " + order.ref, "Answer it", () => reply(order, f), { kind: "btn main" });
  return h(
    "div",
    { class: "note order" },
    h("h3", {}, h("bdi", {}, order.title)),
    order.text && h("p", { dir: "auto" }, order.text),
    h(
      "p",
      { class: "muted" },
      "From ",
      who(order.from),
      `. By ${when(order.due)}. `,
      order.price ? `You'd get ${order.pay_text}.` : "For thanks.",
    ),
    above(order) && warning(order),
    order.keep &&
      h(
        "p",
        {},
        `${size(order.keep.size)}, for ${many(order.keep.times, "day")}. Once a day they ask for a few pieces, to see that it is still there. PopperPad answers by itself while it is open.`,
      ),
    h(
      "div",
      { class: "row" },
      order.keep
        ? button("Yes, keep it", () => take(order, f, { auto: true }, "It's coming. You'll find it on the shelf."), {
            kind: "main",
            busy: "answer",
          })
        : more.button,
      order.to_me &&
        button(
          "No thanks",
          () => send("refuse", "answer", { order: order.ref, no: true }, "They know, and can ask somebody else."),
          { kind: "bare", busy: "refuse" },
        ),
    ),
    goFirst(order, f),
    !order.keep && more.body,
  );
}

/** Whether it pays more than still fits. The server says how much that is, for whose promises they are and for who asks. */
const above = (order) => order.price * (order.keep?.times ?? 1) > (order.room ?? known(order) ?? 0);
/** Some servers only say how much fits for each person. For a stranger that is nothing. */
const known = (order) => get("/api/swaps").value?.people?.find((p) => p.id === order.from.id)?.room;

function warning(order) {
  const issuer = order.issuer ?? order.from,
    theirs = issuer.id === order.from.id;
  return h(
    "p",
    {},
    "This pays with ",
    issuer.me ? "your own promises" : ["promises of ", who(issuer)],
    ", and it is more ",
    theirs && "of them ",
    "than you accept so far. You'd be going first: ",
    // With somebody else's promises the one who asks can also take the payment back.
    theirs ? "if they never pay back, your work was a present." : "if it is never paid, your work was a present.",
  );
}

/**
 * Hand over an answer, or let this computer find one. The server refuses what would be a gift, unless its owner has
 * said yes to going first, and the page then asks for exactly that.
 */
const take = (order, f, body, told) =>
  act("answer", async () => {
    f.wrong = null;
    const doubt = (why) => {
      f.asks = { say: why, body, told };
      repaint();
      requestAnimationFrame(() => document.getElementById("first-" + order.ref)?.focus());
    };
    if (order.room == null && above(order) && !body.first) {
      doubt("You accept fewer of their promises so far than this pays.");
      return;
    }
    try {
      const got = await post("/api/swaps/answer", { order: order.ref, ...body }, 120);
      f.asks = null;
      toast(got.say ?? told);
      await refresh("/api/swaps");
    } catch (error) {
      if (error.code === "first") {
        doubt(error.message);
      } else if (error.code === "wrong") {
        f.asks = null;
        f.wrong = error.message; // what the check says about it belongs next to the answer
      } else throw error;
    }
  });

/** The second question, on its own, after the first click. */
function goFirst(order, f) {
  if (!f.asks) return null;
  const { say: why, body, told } = f.asks;
  return h(
    "div",
    { class: "go-first", role: "group", "aria-labelledby": "first-" + order.ref },
    h("h4", { id: "first-" + order.ref, tabindex: -1 }, "Go first?"),
    h("p", {}, why),
    h(
      "div",
      { class: "row" },
      button("Go first", () => take(order, f, { ...body, first: true }, told), { kind: "plain", busy: "answer" }),
      button(
        "Not now",
        () => {
          f.asks = null;
          repaint();
        },
        { kind: "plain" },
      ),
    ),
  );
}

function reply(order, f) {
  const mine = () => {
    try {
      f.value = sent(order.family, f.text);
      f.wrong = null;
    } catch (error) {
      f.wrong = error.message;
      repaint();
      return;
    }
    void take(order, f, f.value);
  };
  return [
    app.home.helper.can_run &&
      h(
        "div",
        { class: "row" },
        button("Let my computer do it", () => take(order, f, { auto: true }, "Your computer is on it."), {
          kind: "plain",
          busy: "answer",
        }),
        h("span", { class: "muted" }, "Within your limits."),
      ),
    field(
      "Or answer by hand",
      h("textarea", {
        class: "code",
        id: "reply-" + order.ref,
        rows: 3,
        spellcheck: "false",
        "aria-describedby": `reply-${order.ref}-hint`,
        value: f.text,
        oninput: (event) => {
          f.text = event.target.value;
          f.asks = null; // the question was about the answer before
        },
      }),
      { id: "reply-" + order.ref, hint: formOf(order.family).hint },
    ),
    f.wrong && h("p", { class: "wrong", role: "alert" }, f.wrong),
    h("div", { class: "row" }, button("Send", mine, { kind: "plain", busy: "answer" })),
  ];
}

/** A request that is under way or over: mine, or one I said yes to. */
function dealRow(order) {
  const again = app.forms["check " + order.ref],
    back = order.outcome;
  const check = () =>
    act("check", async () => {
      const got = await post(`/api/library/${order.ref}/check`, {}, 120);
      app.forms["check " + order.ref] = got;
      say(got.say);
    });
  const more =
    back &&
    fold("outcome " + order.ref, "See the answer", () =>
      h(
        "div",
        { class: "note" },
        picture(back.picture),
        h("pre", { class: "said", tabindex: 0, "aria-label": "The answer as it came" }, back.text),
        h("div", { class: "row" }, button("Check it again here", check, { kind: "plain", busy: "check" })),
        again && h("p", { class: "told" }, icon(again.ok ? "check" : "cross"), h("span", {}, again.say)),
      ),
    );
  return h(
    "li",
    { key: order.ref },
    h(
      "div",
      {},
      h("h3", {}, h("bdi", {}, order.title)),
      h(
        "p",
        { class: "muted" },
        !order.mine ? ["For ", who(order.from), ". "] : order.to ? ["To ", who(order.to), ". "] : "To anybody. ",
        (order.mine ? MINE : THEIRS)[order.state] ?? "",
        order.price > 0 && !["refused", "late"].includes(order.state) && ` For ${order.pay_text}.`,
        more && [" ", more.button],
      ),
      more && more.body,
    ),
    h("span", { class: "muted" }, order.outcome ? when(back.at) : order.due > now() ? `by ${when(order.due)}` : ""),
  );
}

function askForm(people) {
  const more = fold(
    "ask",
    "Ask for help",
    () =>
      ready("/api/families", ({ families }) => {
        const fit = families.filter((family) => family.plays.includes("order")),
          f = (app.forms.ask ??= { to: "", family: null, params: {}, text: "", price: 0, days: 2 });
        const family = fit.find((item) => item.name === f.family) ?? fit[0];
        if (!family) return quiet("There is nothing to ask for yet.");
        if (f.family !== family.name) {
          f.family = family.name;
          f.params = example(family);
        }
        const go = () => {
          let params;
          try {
            params = readParams(family, f.params);
            f.wrong = null;
          } catch (error) {
            f.wrong = error.message;
            repaint();
            return;
          }
          void send(
            "ask",
            "order",
            {
              to: f.to || null,
              task: { family: family.name, params, shard: null },
              price: f.to ? f.price : 0,
              issuer: null,
              due: Math.round(now()) + f.days * 86400,
              text: f.text,
            },
            "Asked.",
          ).then((got) => {
            if (got) {
              delete app.forms.ask;
              app.open.delete("ask");
              repaint();
            }
          });
        };
        return h(
          "form",
          {
            class: "note",
            novalidate: true,
            onsubmit: (event) => {
              event.preventDefault();
              go();
            },
          },
          field(
            "What do you need?",
            h(
              "select",
              {
                id: "ask-family",
                onchange: (event) => {
                  f.family = event.target.value;
                  f.params = example(fit.find((item) => item.name === f.family));
                  repaint();
                },
              },
              fit.map((item) => h("option", { value: item.name, selected: item === family }, item.title)),
            ),
            { id: "ask-family", hint: family.about },
          ),
          familyFields(family, f.params, "ask"),
          field(
            "From whom?",
            h(
              "select",
              {
                id: "ask-to",
                onchange: (event) => {
                  f.to = event.target.value;
                  repaint();
                },
              },
              h("option", { value: "", selected: !f.to }, "Anybody, for thanks"),
              people.map((p) => h("option", { value: p.id, selected: p.id === f.to }, p.name)),
            ),
            { id: "ask-to" },
          ),
          f.to &&
            field("Units you promise", number(f, "price", { min: 0 }), {
              id: "f-price",
              hint: "You can also pay with what they owe you. That goes first.",
            }),
          field(
            "Anything they should know",
            h("input", {
              type: "text",
              id: "ask-text",
              maxlength: 280,
              value: f.text,
              oninput: (event) => {
                f.text = event.target.value;
              },
            }),
            { id: "ask-text" },
          ),
          f.wrong && h("p", { class: "wrong", role: "alert" }, f.wrong),
          h("div", { class: "row" }, button("Ask", go, { kind: "main", busy: "ask" })),
        );
      }),
    { kind: "btn plain" },
  );
  return [h("div", { class: "row after" }, more.button), more.body];
}

const KIND = {
  computer: "Computer time",
  space: "Space for files",
  checking: "A careful eye",
  other: "Something else",
};
const offer = (item) =>
  h(
    "li",
    { key: item.ref },
    h("p", {}, h("strong", {}, KIND[item.what] ?? KIND.other), ". ", item.text),
    h("p", { class: "muted" }, item.mine ? "Your offer" : ["From ", who(item.who)], `, until ${when(item.until)}.`),
  );

function offerForm() {
  const f = (app.forms.offer ??= { what: "computer", text: "", units: 100, days: 14 });
  const go = () => {
    if (f.text.trim().length < 4) {
      f.wrong = "Say in a few words what you can do.";
      repaint();
      return;
    }
    void send(
      "offer",
      "offer",
      { what: f.what, text: f.text.trim(), units: f.units || 0, until: Math.round(now()) + f.days * 86400 },
      "Your offer is up.",
    ).then((got) => {
      if (!got) return; // what was typed stays, to be put right
      delete app.forms.offer;
      app.open.delete("offer");
      repaint();
    });
  };
  const more = fold(
    "offer",
    "Offer something",
    () =>
      h(
        "form",
        {
          class: "note",
          novalidate: true,
          onsubmit: (event) => {
            event.preventDefault();
            go();
          },
        },
        field(
          "What can you lend?",
          h(
            "select",
            {
              id: "offer-what",
              onchange: (event) => {
                f.what = event.target.value;
              },
            },
            Object.entries(KIND).map(([value, label]) => h("option", { value, selected: value === f.what }, label)),
          ),
          { id: "offer-what" },
        ),
        field(
          "In your own words",
          h("input", {
            type: "text",
            id: "offer-text",
            maxlength: 200,
            value: f.text,
            oninput: (event) => {
              f.text = event.target.value;
            },
          }),
          { id: "offer-text", hint: "Like: a quiet desktop, evenings and weekends." },
        ),
        f.wrong && h("p", { class: "wrong", role: "alert" }, f.wrong),
        h("div", { class: "row" }, button("Put it up", go, { kind: "main", busy: "offer" })),
        quiet("An offer is a hint, not a promise. You decide each time."),
      ),
    { kind: "btn plain" },
  );
  return [h("div", { class: "row after" }, more.button), more.body];
}

/* ---- circles and the shelf ---- */

function circle(it) {
  const amount = it.edges[0]?.amount ?? 0,
    agreed = it.agreed?.length ?? 0,
    first = it.edges.find((edge) => edge.from.me),
    last = it.edges.find((edge) => edge.to.me);
  return h(
    "div",
    { class: "note circle", key: it.ref },
    circleDrawing(it),
    h(
      "div",
      {},
      h("h3", {}, "These promises run in a ring"),
      h(
        "p",
        {},
        `You owe `,
        who(first?.to),
        ". ",
        who(last?.from),
        ` owes you. Go round once and everybody is owed ${num(amount)} by the next. So all of you can cross out ${num(amount)}, and nobody has to do anything.`,
      ),
      h(
        "p",
        { class: "muted" },
        `${num(agreed)} of ${num(it.edges.length)} have agreed. It counts only if everyone does by ${when(it.until)}. `,
        who(it.closer),
        " closes it.",
      ),
      it.need_me
        ? h(
            "div",
            { class: "row" },
            button("Agree", () => send("circle", "circle", { agree: it.ref }, "Agreed."), {
              kind: "main",
              busy: "circle",
            }),
          )
        : h("p", { class: "told" }, "You have agreed."),
    ),
  );
}

const KEPT = {
  asked: " has not said yes yet.",
  refused: " said no. You owe nothing for it.",
  late: " did not show it in time.",
  done: " kept it for you to the end.",
};

function shelf(items, people) {
  const f = (app.forms.keep ??= { path: "", to: people[0]?.id, days: 30, price: 10 });
  const go = () => {
    if (!f.path.trim()) {
      f.wrong = "Say where the file is.";
      repaint();
      return;
    }
    void send(
      "keep",
      "keep",
      { to: f.to, path: f.path.trim(), every: 86400, times: f.days, price: f.price },
      "Asked.",
    ).then((got) => {
      if (!got) return; // what was typed stays, to be put right
      delete app.forms.keep;
      app.open.delete("keep");
      repaint();
    });
  };
  const more = fold(
    "keep",
    "Ask somebody to keep a file",
    () =>
      h(
        "form",
        {
          class: "note",
          novalidate: true,
          onsubmit: (event) => {
            event.preventDefault();
            go();
          },
        },
        field(
          "Where is the file on this computer?",
          h("input", {
            type: "text",
            id: "keep-path",
            spellcheck: "false",
            value: f.path,
            oninput: (event) => {
              f.path = event.target.value;
            },
          }),
          {
            id: "keep-path",
            hint: "They get a locked copy that only you can open again. Keep your own copy all the same.",
          },
        ),
        h(
          "div",
          { class: "fields" },
          field(
            "Who keeps it?",
            h(
              "select",
              {
                id: "keep-to",
                onchange: (event) => {
                  f.to = event.target.value;
                },
              },
              people.map((p) => h("option", { value: p.id, selected: p.id === f.to }, p.name)),
            ),
            { id: "keep-to" },
          ),
          field("Days", number(f, "days", { min: 1, max: 366 }), { id: "f-days" }),
          field("Units for each day", number(f, "price", { min: 0 }), { id: "f-price" }),
        ),
        f.wrong && h("p", { class: "wrong", role: "alert" }, f.wrong),
        h("div", { class: "row" }, button("Ask", go, { kind: "main", busy: "keep" })),
      ),
    { kind: "btn plain" },
  );
  return section(
    "The shelf",
    { id: "shelf" },
    h(
      "p",
      { class: "about" },
      "Files kept for each other. Once a day the owner asks for 20 random pieces. If even a hundredth of a file is gone, a month of asking finds out 399 times in 400. Nobody can be forced to hand a file back, so keep a copy of what matters.",
    ),
    items.length
      ? h(
          "ul",
          { class: "shelf" },
          items.map((item) =>
            h(
              "li",
              { key: item.ref },
              h(
                "div",
                {},
                h("h3", {}, h("bdi", {}, item.name)),
                h(
                  "p",
                  { class: "muted" },
                  size(item.size),
                  ". ",
                  item.mine
                    ? [who(item.keeper), KEPT[item.state] ?? " keeps it for you."]
                    : item.gone
                      ? item.state === "late"
                        ? ["You wanted to keep it for ", who(item.owner), ". It didn't get here in time."]
                        : ["You kept it for ", who(item.owner), "."]
                      : ["You keep it for ", who(item.owner), item.here ? "." : ". It is still on its way to you."],
                ),
              ),
              h(
                "p",
                {},
                item.passed + item.missed > 0 &&
                  `Still there on ${num(item.passed)} of ${many(item.passed + item.missed, "day")}. `,
                item.unseen > 0 &&
                  `${many(item.unseen, "answer")} said to be there ${item.unseen === 1 ? "has" : "have"} not arrived, so nobody can tell. `,
                !item.gone &&
                  ["asked", "kept"].includes(item.state ?? "kept") &&
                  h("span", { class: "muted" }, `Next look ${when(item.next_check)}, until ${when(item.until)}.`),
              ),
            ),
          ),
        )
      : quiet("The shelf is empty."),
    h("div", { class: "row after" }, more.button),
    more.body,
  );
}
