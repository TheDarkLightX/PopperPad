// Small helpers to build and update the page. Text only ever goes in as text nodes and attributes,
// so nothing a stranger writes can become markup.

const SVG = "http://www.w3.org/2000/svg";

export const h = (tag, props, ...kids) => fill(document.createElement(tag), props, kids);
export const s = (tag, props, ...kids) => fill(document.createElementNS(SVG, tag), props, kids);

function fill(node, props, kids) {
  for (const [name, value] of Object.entries(props ?? {})) {
    if (value === null || value === undefined || value === false) continue;
    if (name.startsWith("on")) {
      node[name] = value;
      (node.pp ??= {})[name] = value;
    } else if (name === "vars") {
      for (const [key, v] of Object.entries(value)) node.style.setProperty(key, v);
    } else if (
      name === "checked" ||
      name === "selected" ||
      name === "disabled" ||
      name === "hidden" ||
      name === "readonly"
    ) {
      node.setAttribute(name, "");
    } else if (name === "value" && node.tagName === "TEXTAREA") {
      node.defaultValue = value;
    } else {
      node.setAttribute(name === "key" ? "data-key" : name, value === true ? "true" : String(value));
    }
  }
  add(node, kids);
  return node;
}

function add(node, kids) {
  for (const kid of kids) {
    if (kid === null || kid === undefined || kid === false || kid === "") continue;
    if (Array.isArray(kid)) add(node, kid);
    else node.append(kid instanceof Node ? kid : String(kid));
  }
}

const keyOf = (node) => (node.nodeType === 1 ? node.getAttribute("data-key") : null);
const alike = (a, b) => a.nodeType === b.nodeType && a.nodeName === b.nodeName && keyOf(a) === keyOf(b);

/** Change `old` into `fresh` in place, so that focus, typed text and running motion survive a refresh. */
export function morph(old, fresh) {
  if (!alike(old, fresh)) {
    const next = grown(fresh);
    old.replaceWith(next);
    return next;
  }
  if (old.nodeType !== 1) {
    if (old.nodeValue !== fresh.nodeValue) old.nodeValue = fresh.nodeValue;
    return old;
  }
  const sig = old.getAttribute("data-sig");
  if (fresh.make) {
    if (sig === fresh.getAttribute("data-sig")) return old;
    const next = real(fresh);
    old.replaceWith(next);
    return next;
  }
  const picked = old.tagName === "SELECT" ? fresh.value : null;
  attributes(old, fresh);
  if (old.tagName !== "TEXTAREA") children(old, fresh);
  if (picked !== null && picked !== old.value && old !== document.activeElement) old.value = picked;
  return old;
}

function attributes(old, fresh) {
  const typed = "value" in old && "defaultValue" in old;
  const before = typed ? old.defaultValue : null;
  for (const { name } of [...old.attributes]) {
    if (name === "style" || (name === "open" && old.tagName === "DETAILS")) continue;
    if (!fresh.hasAttribute(name)) old.removeAttribute(name);
  }
  for (const { name, value } of [...fresh.attributes]) {
    if (name === "style" || (name === "open" && old.tagName === "DETAILS")) continue;
    if (old.getAttribute(name) !== value) old.setAttribute(name, value);
  }
  if (old.style && old.style.cssText !== fresh.style.cssText) old.style.cssText = fresh.style.cssText;
  if (typed && fresh.defaultValue !== before) {
    old.defaultValue = fresh.defaultValue;
    if (old !== document.activeElement) old.value = fresh.defaultValue;
  }
  if (old.type === "checkbox" || old.type === "radio") old.checked = fresh.hasAttribute("checked");
  for (const name of new Set([...Object.keys(old.pp ?? {}), ...Object.keys(fresh.pp ?? {})]))
    old[name] = fresh.pp?.[name] ?? null;
  old.pp = fresh.pp;
}

function children(old, fresh) {
  const want = [...fresh.childNodes];
  const keyed = new Map();
  for (const kid of old.childNodes) if (keyOf(kid)) keyed.set(keyOf(kid), kid);
  let at = old.firstChild;
  for (const kid of want) {
    const same = keyOf(kid) ? keyed.get(keyOf(kid)) : null;
    if (same && alike(same, kid)) {
      if (same !== at) old.insertBefore(same, at);
      at = morph(same, kid).nextSibling;
    } else if (at && alike(at, kid)) {
      at = morph(at, kid).nextSibling;
    } else {
      old.insertBefore(grown(kid), at);
    }
  }
  while (at) {
    const next = at.nextSibling;
    at.remove();
    at = next;
  }
}

/** A drawing is made only when `what` differs from what is on the page already. Until then it is an empty stand-in. */
export function drawing(what, make) {
  const stand = document.createElementNS(SVG, "svg");
  stand.setAttribute("data-sig", typeof what === "string" ? what : JSON.stringify(what));
  stand.make = make;
  return stand;
}

/** Turn the stand-ins inside a node that is about to be shown into real drawings. */
function grown(node) {
  if (node.make) return real(node);
  if (node.nodeType === 1)
    for (const stand of [...node.querySelectorAll("svg[data-sig]")]) if (stand.make) stand.replaceWith(real(stand));
  return node;
}

function real(stand) {
  const node = stand.make();
  node.setAttribute("data-sig", stand.getAttribute("data-sig"));
  if (stand.hasAttribute("data-key")) node.setAttribute("data-key", stand.getAttribute("data-key"));
  return node;
}

export const store = {
  get(key, otherwise = null) {
    try {
      return localStorage.getItem("pp." + key) ?? otherwise;
    } catch {
      return otherwise;
    }
  },
  set(key, value) {
    try {
      value === null ? localStorage.removeItem("pp." + key) : localStorage.setItem("pp." + key, value);
    } catch {
      /* private window */
    }
  },
};
