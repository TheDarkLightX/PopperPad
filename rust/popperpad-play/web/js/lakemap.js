// A frontier drawn as the lake itself. Every patch of work is a patch of mist, near ones first.
// A checked patch clears. A patch that broke the claim holds a black swan.
import { h, s, drawing } from "./dom.js";
import { app, repaint } from "./app.js";
import { birdShape, dice, seedOf, swanShape } from "./art.js";
import { mist, ripples } from "./scene.js";
import { num } from "./words.js";

const W = 1000,
  H = 440,
  FAR = 86,
  NEAR = 430;
const MOST = 4000; // more patches than this would be thinner than a pixel, so neighbours are drawn as one
const f = (x) => x.toFixed(1);

export const TILE = {
  ".": ["mist", "Nobody has looked yet"],
  w: ["dealt", "Somebody is checking it now"],
  m: ["mine", "Your computer is checking it"],
  d: ["clear", "Checked"],
  y: ["yours", "Checked by you"],
  f: ["found", "Broke the claim"],
};

const half = (y) => (W / 2 + 60) * (0.62 + 0.38 * ((y - FAR) / (NEAR - FAR)) ** 0.8); // the shores draw together far away

function rows(first) {
  const out = [];
  let y = NEAR,
    high = first;
  while (y - high > FAR + 6) {
    const wide = high * 3.1,
      fits = Math.max(1, Math.floor((2 * half(y - high / 2) - 8) / wide));
    out.push({ y: y - high / 2, high, wide, fits });
    y -= high;
    high = Math.max(high * 0.945, first * 0.3);
  }
  return out;
}

/** The largest patches that still leave room for all of them. */
function layout(count) {
  let small = 1.2,
    large = 150;
  for (let i = 0; i < 26; i++) {
    const middle = (small + large) / 2;
    if (rows(middle).reduce((sum, row) => sum + row.fits, 0) >= count) small = middle;
    else large = middle;
  }
  const spots = [];
  for (const row of rows(small)) {
    const here = Math.min(row.fits, count - spots.length),
      whole = row.fits * row.wide;
    for (let i = 0; i < here; i++)
      spots.push({ x: W / 2 - whole / 2 + (i + 0.5) * row.wide, y: row.y, w: row.wide, h: row.high });
    if (spots.length === count) break;
  }
  return spots;
}

function patch({ x, y, w, h: tall }, rand, grow = 1) {
  const a = w * 0.52 * grow,
    b = tall * 0.5 * grow,
    j = () => 0.82 + rand() * 0.3;
  return `M${f(x - a * j())} ${f(y)}C${f(x - a * j())} ${f(y - b * 1.1)} ${f(x - a * 0.5)} ${f(y - b * j())} ${f(x)} ${f(y - b * j())}S${f(x + a * j())} ${f(y - b * 0.9)} ${f(x + a * j())} ${f(y)}S${f(x + a * 0.4)} ${f(y + b * j())} ${f(x)} ${f(y + b * j())}S${f(x - a)} ${f(y + b * 0.8)} ${f(x - a * j())} ${f(y)}Z`;
}
/** A lily pad: a flat leaf with one cut, left where your computer has been. */
const pad = ({ x, y, w, h: tall }, rand) => {
  const a = Math.min(w * 0.2, tall * 0.52),
    b = a * 0.42,
    dx = (rand() - 0.5) * w * 0.4,
    t = 0.5 + rand() * 1.6,
    cx = x + dx;
  const end = (turn) => `${f(cx + a * Math.cos(turn))} ${f(y + b * Math.sin(turn))}`;
  return `M${f(cx)} ${f(y)}L${end(t)}A${f(a)} ${f(b)} 0 1 1 ${end(t - 0.55)}Z`;
};
const wavelet = ({ x, y, w }, rand) => {
  const long = w * (0.3 + rand() * 0.3),
    dx = (rand() - 0.5) * w * 0.3;
  return `M${f(x + dx - long / 2)} ${f(y)}q${f(long / 4)} -1.6 ${f(long / 2)} 0t${f(long / 2)} 0`;
};

const RANK = "yd.wmf";
/** Join neighbours when there are too many to draw. The most telling state of a group wins. */
export function grouped(states) {
  const per = Math.ceil(states.length / MOST);
  if (per <= 1) return { states, per: 1 };
  let out = "";
  for (let i = 0; i < states.length; i += per) {
    out += [...states.slice(i, i + per)].reduce((best, c) => (RANK.indexOf(c) > RANK.indexOf(best) ? c : best));
  }
  return { states: out, per };
}

export function lakeMap(map, name, { small = false } = {}) {
  const clean = String(map.states ?? "").replace(/[^.wmdyf]/g, ".") || ".";
  const { states, per } = grouped(clean),
    id = "patch " + name,
    at = app.forms[id];
  const spots = layoutOnce(states.length),
    here = at === undefined ? null : spots[Math.floor(at / per)];
  const count = (c) => [...clean].filter((x) => x === c).length,
    checked = count("d") + count("y") + count("f");
  const label = `The lake: ${num(checked)} of ${num(clean.length)} patches are clear${count("f") ? `, and ${count("f")} broke the claim` : ""}.`;
  const touch = (event) => {
    const point = new DOMPoint(event.clientX, event.clientY).matrixTransform(
      event.currentTarget.getScreenCTM().inverse(),
    );
    const far = spots.map((spot) => ((spot.x - point.x) / 3) ** 2 + (spot.y - point.y) ** 2);
    app.forms[id] = far.indexOf(Math.min(...far)) * per;
    repaint();
  };
  const picture = drawing({ states, small, name }, () => {
    const cleared = small ? [] : fresh(before.get(name), states);
    before.set(name, states);
    return draw(
      states,
      spots,
      name,
      small,
      cleared,
      small ? { "aria-hidden": true } : { role: "img", "aria-label": label, onclick: touch },
    );
  });
  if (small) return picture;
  const pick = (event) => {
    app.forms[id] = Number(event.target.value) - 1;
    repaint();
  };
  const from = map.first ?? 0,
    first = at ?? 0,
    letter = clean[first],
    find = map.finds?.find((item) => item.tile === from + first);
  return h(
    "figure",
    { class: "lakemap" },
    h(
      "div",
      { class: "lakemap-art" },
      picture,
      here &&
        h("span", {
          class: "ringed",
          vars: { "--x": here.x / W, "--y": here.y / H, "--w": Math.max(here.w, 26) / W },
          "aria-hidden": true,
        }),
    ),
    h(
      "figcaption",
      {},
      map.count > clean.length &&
        h(
          "p",
          { class: "muted" },
          map.first === undefined
            ? `Each mark stands for ${num(Math.ceil(map.count / clean.length))} patches.`
            : `Patches ${num(from + 1)} to ${num(from + clean.length)} of ${num(map.count)}, around the edge of the mist.`,
        ),
      h(
        "ul",
        { class: "legend" },
        Object.entries(TILE)
          .filter(([c]) => c !== "f" || count("f"))
          .map(
            ([c, [cls, label]]) =>
              count(c) > 0 && h("li", {}, sample(c, cls), `${label}: `, h("strong", {}, num(count(c)))),
          ),
      ),
      h(
        "div",
        { class: "peek" },
        h("label", { for: id.replace(/\W+/g, "-") }, "Look at one patch"),
        h("input", {
          type: "range",
          id: id.replace(/\W+/g, "-"),
          min: 1,
          max: clean.length,
          value: first + 1,
          oninput: pick,
          "aria-valuetext": `Patch ${from + first + 1}: ${TILE[letter][1]}`,
        }),
        h("output", {}, `Patch ${num(from + first + 1)}. ${TILE[letter][1]}.${find ? " " + find.text : ""}`),
      ),
    ),
  );
}

const before = new Map();
/** Patches that cleared since the last drawing. A long absence is not replayed. */
const fresh = (old, states) =>
  old?.length !== states.length
    ? []
    : [...states]
        .map((c, i) => ("dyf".includes(c) && ".wm".includes(old[i]) ? i : -1))
        .filter((i) => i >= 0)
        .slice(0, 24);

const layouts = new Map();
function layoutOnce(count) {
  if (!layouts.has(count)) layouts.set(count, layout(count));
  return layouts.get(count);
}

const sample = (c, cls) =>
  s(
    "svg",
    { class: "sample", viewBox: c === "f" ? "0 0 236 184" : "0 0 40 20", "aria-hidden": true },
    c === "f"
      ? swanShape()
      : [
          s("rect", { class: "sc-water", width: 40, height: 20, rx: 5 }),
          marks(c, [{ x: 20, y: 10, w: 34, h: 16 }], dice(2), cls),
        ],
  );

function marks(c, spots, rand, cls = TILE[c][0]) {
  if (c === "d" || c === "y")
    return s("path", {
      class: `tile ${cls}`,
      d: spots.map((spot) => (c === "y" ? pad(spot, rand) : wavelet(spot, rand))).join(""),
    });
  const roomy = c === "m" && spots[0]?.w > 60,
    shape = s("path", {
      class: `tile ${cls} ${roomy ? "roomy" : ""}`,
      d: spots.map((spot) => patch(spot, rand, c === "." ? 1.3 : 0.86)).join(""),
    });
  if (roomy)
    return [
      shape,
      spots.map(({ x, y, w }) =>
        s(
          "g",
          { transform: `translate(${f(x - w * 0.17)} ${f(y - w * 0.26)}) scale(${((w * 0.34) / 64).toFixed(3)})` },
          birdShape(app.home?.me),
        ),
      ),
    ];
  return c === "m"
    ? [
        shape,
        s("path", {
          class: "tile mine-dot",
          d: spots.map(({ x, y, h: tall }) => `M${f(x)} ${f(y)}m${f(-tall * 0.16)} 0h${f(tall * 0.32)}`).join(""),
          "stroke-width": f(Math.max(3, spots[0]?.h * 0.36 || 3)),
        }),
      ]
    : shape;
}

function draw(states, spots, name, small, cleared, props) {
  const rand = dice(seedOf(name)),
    by = {};
  [...states].forEach((c, i) => (by[c] ??= []).push(spots[i]));
  const left = [],
    right = [];
  for (let y = FAR; y <= H + 10; y += 12) {
    const wide = half(Math.min(y, NEAR)) + 6 + Math.sin(y / 17) * 5;
    left.push(`L${f(W / 2 - wide)} ${y}`);
    right.unshift(`L${f(W / 2 + wide)} ${y}`);
  }
  const trees = [];
  for (let x = -10; x < W + 20; x += 9 + rand() * 13) {
    const tall = 12 + 30 * Math.abs(Math.sin(x / 130)) * rand() + 8 * rand(),
      r = 6 + rand() * 8;
    trees.push(`M${f(x - r)} ${FAR + 3}Q${f(x - r)} ${f(FAR - tall)} ${f(x)} ${f(FAR - tall)}T${f(x + r)} ${FAR + 3}Z`);
  }
  return s(
    "svg",
    {
      class: "lakemap-svg",
      viewBox: small ? `120 40 ${W - 240} ${H - 60}` : `0 0 ${W} ${H}`,
      ...props,
      preserveAspectRatio: small ? "xMidYMid slice" : "xMidYMid meet",
    },
    s("rect", { class: "map-land", width: W, height: H }),
    s("path", { class: "map-sky", d: `M0 0H${W}V${FAR - 20}H0Z` }),
    s("path", { class: "map-hill", d: `M0 ${FAR}V46C120 30 240 58 380 44S640 22 780 40S940 30 ${W} 48V${FAR}Z` }),
    s("path", { class: "sc-pen", d: `M0 46C120 30 240 58 380 44S640 22 780 40S940 30 ${W} 48` }),
    s("path", { class: "sc-tree", d: trees.join("") }),
    s("path", {
      class: "sc-water",
      d: `M${W / 2 - half(FAR)} ${FAR}${left.join("")}${right.join("")}L${W / 2 + half(FAR)} ${FAR}Z`,
    }),
    s("path", {
      class: "sc-pen",
      d: `M${W / 2 - half(FAR)} ${FAR}${left.join("")}M${W / 2 + half(FAR)} ${H + 10}${right.join("")}`,
    }),
    small && ripples(rand, 30, FAR + 10, H, W),
    ["d", "y", "w", "m", "."].map((c) => by[c] && marks(c, by[c], rand)),
    cleared.map((i) => [
      s("path", { class: "tile mist lifting", d: patch(spots[i], rand, 1.2) }),
      s("ellipse", {
        class: "lifted",
        cx: f(spots[i].x),
        cy: f(spots[i].y),
        rx: f(spots[i].w * 0.6),
        ry: f(spots[i].h * 0.5),
      }),
    ]),
    by["."]?.length > 6 && mist(rand, 0.16, FAR - 4, FAR + 40, W),
    (by.f ?? []).map(({ x, y, w }) => {
      const wide = Math.max(w * 1.5, small ? 96 : 62),
        k = wide / 236;
      return s(
        "g",
        { class: "map-swan", transform: `translate(${f(x - wide / 2)} ${f(y - 150 * k)}) scale(${k.toFixed(3)})` },
        s("ellipse", { class: "map-glow", cx: 112, cy: 172, rx: 150, ry: 26 }),
        swanShape(),
      );
    }),
  );
}
