// The owner's rules for this computer, as sentences with the numbers inside them.
import { h } from "./dom.js";
import { app, helper, repaint, toast } from "./app.js";
import { button } from "./ui.js";
import { hour } from "./words.js";

const HOURS = [...Array(24).keys()];

export function draft(limits) {
  app.forms.limits ??= { ...limits, quiet: limits.quiet ? [...limits.quiet] : null };
  return app.forms.limits;
}

const change = (set) => (event) => {
  set(event.target);
  repaint();
};

const hours = (value, label, set) =>
  h(
    "select",
    { "aria-label": label, onchange: change((node) => set(Number(node.value))) },
    HOURS.map((n) => h("option", { value: n, selected: n === value }, hour(n))),
  );

const step = (label, less, more, value, words) =>
  h(
    "span",
    { class: "stepper", role: "group", "aria-label": label },
    h("button", { type: "button", onclick: less, disabled: !less, "aria-label": "Fewer" }, "−"),
    h("output", {}, value),
    h("button", { type: "button", onclick: more, disabled: !more, "aria-label": "More" }, "+"),
    words,
  );

const put = (edit) => () => {
  edit();
  repaint();
};

/** Something the rules depend on can't be seen here, and the owner said to go on without. The server then allows less. */
export const gentle = (form, helper) => Boolean(form.unwatched && helper.blind);

/** The line about heat. A computer that hides its temperature gets no promise about it. */
function warmth(form, { sensors, blind }) {
  if (sensors?.celsius == null)
    return blind === "heat"
      ? "never for heat, because this computer doesn't tell its temperature"
      : "when it gets warm";
  return [
    "when it gets warmer than ",
    step(
      "Warmest allowed",
      form.celsius > 40
        ? put(() => {
            form.celsius -= 1;
          })
        : null,
      form.celsius < 90
        ? put(() => {
            form.celsius += 1;
          })
        : null,
      `${form.celsius} °C`,
    ),
    h("span", { class: "muted" }, ` It is ${sensors.celsius} °C now.`),
  ];
}

/** Rows of [lead, sentence]. The consent page and the settings use the same ones, so they cannot drift apart. */
export function rules(form, helper) {
  return [
    [
      "It stops",
      h(
        "span",
        {},
        warmth(form, helper),
        h(
          "label",
          { class: "tick-row" },
          h("input", {
            type: "checkbox",
            checked: !form.battery,
            onchange: change((node) => {
              form.battery = !node.checked;
            }),
          }),
          "whenever it runs on battery",
          helper.blind === "power" && ", but this computer doesn't tell",
        ),
        h(
          "label",
          { class: "tick-row" },
          h("input", {
            type: "checkbox",
            checked: form.quiet !== null,
            onchange: change((node) => {
              form.quiet = node.checked ? [22, 8] : null;
            }),
          }),
          "in quiet hours",
        ),
        form.quiet &&
          h(
            "span",
            { class: "quiet-hours" },
            "from ",
            hours(form.quiet[0], "Quiet hours start", (n) => {
              form.quiet[0] = n;
            }),
            " to ",
            hours(form.quiet[1], "Quiet hours end", (n) => {
              form.quiet[1] = n;
            }),
          ),
      ),
    ],
    [
      "It uses",
      gentle(form, helper)
        ? "one core, at most a quarter of the time, and lets your own programs go first. That is little, because nobody can watch the heat or the battery here."
        : h(
            "span",
            {},
            step(
              "Cores",
              form.cores > 1
                ? put(() => {
                    form.cores -= 1;
                  })
                : null,
              form.cores < form.max_cores
                ? put(() => {
                    form.cores += 1;
                  })
                : null,
              form.cores,
              ` of your ${form.max_cores} cores`,
            ),
            ", and lets your own programs go first.",
            h(
              "label",
              { class: "range-row" },
              h("span", {}, `At most ${form.share}% of that time`),
              h("input", {
                type: "range",
                min: 10,
                max: 100,
                step: 10,
                value: form.share,
                oninput: change((node) => {
                  form.share = Number(node.value);
                }),
              }),
            ),
          ),
    ],
  ];
}

/** Only what the form knows. A wish the server has not mentioned is not sent. */
export const outgoing = (form) =>
  Object.fromEntries(
    ["cores", "celsius", "quiet", "battery", "share", "keep_going", "unwatched"]
      .filter((name) => form[name] !== undefined)
      .map((name) => [name, form[name]]),
  );

const wish = (form, name, label, note) =>
  form[name] !== undefined &&
  h(
    "div",
    {},
    h(
      "label",
      { class: "tick-row" },
      h("input", {
        type: "checkbox",
        checked: form[name],
        onchange: change((node) => {
          form[name] = node.checked;
        }),
      }),
      label,
    ),
    note && h("p", { class: "hint inset" }, note),
  );

/** What the program behind the page says it really enforces on this computer. */
export const protections = (list) =>
  list?.length > 0 &&
  h(
    "details",
    {},
    h("summary", {}, "What holds a job in on this computer"),
    h(
      "ul",
      { class: "holds" },
      list.map((line) => h("li", {}, line)),
    ),
  );

export function limitsForm(done) {
  const { helper: it } = app.home,
    form = draft(it.limits);
  return h(
    "div",
    { class: "rules" },
    h(
      "dl",
      {},
      rules(form, it).map(([lead, body]) => h("div", {}, h("dt", {}, lead), h("dd", {}, body))),
      (form.keep_going !== undefined || form.unwatched !== undefined) &&
        h(
          "div",
          {},
          h("dt", {}, "If you say so"),
          h(
            "dd",
            {},
            wish(form, "keep_going", "it keeps helping when this page is closed", "Come back here to stop it."),
            wish(
              form,
              "unwatched",
              "it helps even when we can't read the temperature or the battery",
              "Gently then: one core, at most a quarter of the time.",
            ),
          ),
        ),
    ),
    protections(it.protections),
    h(
      "div",
      { class: "row" },
      button(
        "Keep these",
        async () => {
          await helper({ limits: outgoing(form) });
          delete app.forms.limits;
          toast("Your limits are saved.");
          done();
        },
        { kind: "main", busy: "helper" },
      ),
      button(
        "Leave as it was",
        () => {
          delete app.forms.limits;
          done();
        },
        { kind: "bare" },
      ),
    ),
  );
}
