// Pieces that several places share.
import { h, s } from "./dom.js";
import { app, get, repaint } from "./app.js";
import { icon, swan } from "./art.js";
import { lake, reeds } from "./scene.js";

export const button = (label, onclick, { kind = "plain", busy, disabled, name, ...rest } = {}) =>
  h(
    "button",
    {
      type: "button",
      class: `btn ${kind}`,
      onclick: busy && app.busy.has(busy) ? null : onclick,
      disabled,
      "aria-busy": busy && app.busy.has(busy) ? true : null,
      "aria-label": name,
      ...rest,
    },
    label,
  );

export const link = (label, path, { kind = "link", ...rest } = {}) =>
  h("a", { class: kind, href: "#/" + path, ...rest }, label);

/** The slot in the hide: a sentence above the lake. */
export function view({ title, lead, scene = {}, tall = false, full = false, kids = [] }) {
  const home = app.home,
    people = home?.net?.faces ?? [];
  const swans = scene.swan ?? false;
  return h(
    "section",
    { class: `slot ${full ? "tall full" : tall ? "tall" : "low"}` },
    h(
      "div",
      { class: "slot-art" },
      lake({
        mood: home?.helper?.state ?? "waiting",
        me: home?.me,
        others: people,
        low: !tall && !full,
        ...scene,
        swan: swans,
      }),
      reeds("left"),
      reeds("right", 9),
    ),
    h(
      "div",
      { class: "slot-words" },
      h("h1", { tabindex: -1, id: "title" }, title),
      lead && h("p", { class: "lead" }, lead),
      kids,
    ),
  );
}

export const wave = () => h("hr", { class: "wave" });

export function section(title, props, ...kids) {
  const id = props?.id ?? "s-" + title.toLowerCase().replace(/[^a-z]+/g, "-");
  return h(
    "section",
    { class: `part ${props?.class ?? ""}`, "aria-labelledby": id },
    h("div", { class: "part-head" }, h("h2", { id }, title), props?.side),
    kids,
  );
}

/** Something that folds out in place. The open ones are remembered by name. */
export function fold(name, label, make, { kind = "link" } = {}) {
  const open = app.open.has(name),
    id = `fold-${name.replace(/[^\w]+/g, "-")}`;
  return {
    button: h(
      "button",
      {
        type: "button",
        class: kind,
        "aria-expanded": open ? "true" : "false",
        "aria-controls": id,
        onclick: () => {
          open ? app.open.delete(name) : app.open.add(name);
          repaint();
        },
      },
      label,
    ),
    body: h("div", { id, class: "fold", hidden: !open }, open && make()),
  };
}

export const bar = (part, whole, label) =>
  h(
    "div",
    {
      class: "bar",
      role: "progressbar",
      "aria-label": label,
      "aria-valuemin": 0,
      "aria-valuemax": 100,
      "aria-valuenow": whole > 0 ? Math.floor((100 * part) / whole) : 0,
    },
    h("span", { class: "bar-fill", vars: { "--part": whole > 0 ? Math.min(1, part / whole) : 0 } }),
  );

export const quiet = (text) => h("p", { class: "muted" }, text);

/** Show `make(value)`, or that it is on its way, or what went wrong. */
export function ready(path, make) {
  const { value, trouble } = get(path);
  if (value) return make(value);
  if (trouble) return sorry(trouble);
  return h("div", { class: "coming", "aria-busy": "true" }, h("p", { class: "muted" }, "Looking..."));
}

export const sorry = (trouble) =>
  h(
    "div",
    { class: "sorry" },
    icon("warn"),
    h(
      "div",
      {},
      h("p", {}, trouble.message),
      trouble.act && h("p", { class: "muted" }, trouble.act + "."),
      h("details", {}, h("summary", {}, "Details"), h("p", { class: "muted" }, h("code", {}, trouble.code))),
    ),
  );

export const empty = (title, text, ...kids) =>
  h("div", { class: "empty" }, swan("wanted"), h("div", {}, h("h2", {}, title), h("p", {}, text), kids));

export const field = (label, input, { hint, id } = {}) =>
  h(
    "div",
    { class: "field" },
    h("label", { for: id }, label),
    hint && h("p", { class: "hint", id: id + "-hint" }, hint),
    input,
  );

export function number(form, name, { min = 0, max, label, step = 1, after } = {}) {
  return h(
    "span",
    { class: "number" },
    h("input", {
      type: "number",
      inputmode: "numeric",
      id: `f-${name}`,
      "aria-label": label,
      value: form[name] ?? "",
      min,
      max,
      step,
      oninput: (event) => {
        form[name] = event.target.valueAsNumber;
        repaint();
      },
    }),
    after && h("span", {}, after),
  );
}

export async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

export const tick = (ok) => h("span", { class: `tick ${ok ? "yes" : "no"}` }, icon(ok ? "check" : "cross"));
export { s };
