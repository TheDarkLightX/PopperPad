// The form for a family of problems. The server may describe the fields. If it only sends an example, the example is the form.
import { h } from "./dom.js";
import { repaint } from "./app.js";

const plain = (key) => key.replace(/_/g, " ").replace(/^./, (c) => c.toUpperCase());

export function fieldsOf(family) {
  if (family.fields?.length) return family.fields;
  return Object.entries(family.example ?? {}).map(([key, value]) => {
    const kind = Number.isInteger(value)
      ? "int"
      : typeof value === "string"
        ? value.length > 60 || value.includes("\n")
          ? "long"
          : "text"
        : "json";
    return { key, label: plain(key), kind, help: kind === "json" ? "A list, like the example." : null };
  });
}

export const example = (family) =>
  Object.fromEntries(
    Object.entries(family.example ?? {}).map(([key, value]) => [
      key,
      typeof value === "object" ? JSON.stringify(value) : value,
    ]),
  );

/** Inputs for every field. `params` holds what was typed. */
export const familyFields = (family, params, prefix = "p") =>
  fieldsOf(family).map((field) => {
    const id = `${prefix}-${field.key}`,
      hint = field.help && `${id}-hint`,
      typed = (event) => {
        params[field.key] = field.kind === "int" ? event.target.valueAsNumber : event.target.value;
        repaint();
      };
    const common = {
      id,
      value: params[field.key] ?? "",
      "aria-describedby": hint,
      oninput: typed,
      required: !field.optional,
    };
    const input =
      field.kind === "int"
        ? h("input", { type: "number", inputmode: "numeric", min: field.min, max: field.max, ...common })
        : field.kind === "choice"
          ? h(
              "select",
              { id, "aria-describedby": hint, onchange: typed },
              (field.choices ?? []).map((c) =>
                h("option", { value: c.value ?? c, selected: (c.value ?? c) === params[field.key] }, c.label ?? c),
              ),
            )
          : field.kind === "long" || field.kind === "json"
            ? h("textarea", { class: "code", rows: 5, spellcheck: "false", ...common })
            : h("input", { type: "text", ...common });
    return h(
      "div",
      { class: "field", key: id },
      h("label", { for: id }, field.label),
      field.help && h("p", { class: "hint", id: hint }, field.help),
      input,
    );
  });

/** Turns what was typed into parameters, or says in words what is missing. */
export function readParams(family, params) {
  const out = {},
    fields = fieldsOf(family);
  // A setting without a field goes along as it came. Leaving it out would ask for something else.
  for (const [key, value] of Object.entries(params))
    if (!fields.some((field) => field.key === key))
      out[key] = typeof family.example?.[key] === "object" ? JSON.parse(value) : value;
  for (const field of fields) {
    const value = params[field.key];
    if (field.kind === "int") {
      if (!Number.isSafeInteger(value)) throw new Error(`${field.label} needs a whole number.`);
      if (field.min != null && value < field.min) throw new Error(`${field.label} can't be below ${field.min}.`);
      if (field.max != null && value > field.max) throw new Error(`${field.label} can't be above ${field.max}.`);
      out[field.key] = value;
    } else if (field.kind === "json") {
      try {
        out[field.key] = JSON.parse(value);
      } catch {
        throw new Error(`We couldn't read ${field.label.toLowerCase()}. Compare it with the example.`);
      }
    } else {
      if (!String(value ?? "").trim()) {
        if (field.optional) continue;
        throw new Error(`${field.label} is still empty.`);
      }
      out[field.key] = value;
    }
  }
  return out;
}
