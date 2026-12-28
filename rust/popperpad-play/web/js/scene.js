// The lake as seen from the hide. What it shows is true: the birds are the people around now, your own bird
// sits on its post while your computer rests, and the mist thins as the current job gets done.
import { s, drawing } from "./dom.js";
import { birdOf, birdShape, dice, seedOf, swanShape } from "./art.js";

const W = 1600,
  H = 360,
  SHORE = 168;
const f = (x) => x.toFixed(1);

function ridge(rand, base, tall, from, rise, flat) {
  const a = rand() * 6,
    b = rand() * 6,
    points = [];
  for (let x = -20; x <= W + 20; x += 20) {
    const slope = Math.max(0, (x - from) / W);
    points.push([
      x,
      base - flat * (tall * (0.35 + 0.35 * Math.sin(x / 210 + a) + 0.16 * Math.sin(x / 83 + b)) + rise * slope ** 1.6),
    ]);
  }
  return points;
}
const trace = (points) => points.map(([x, y], i) => `${i ? "L" : "M"}${f(x)} ${f(y)}`).join("");

function hills(rand, flat) {
  const far = ridge(rand, flat < 1 ? 154 : 142, 34, 300, 74, flat),
    near = ridge(rand, 160, 22, 620, 46, flat);
  const hatch = [];
  for (let i = 0; i < 70; i++) {
    // pen strokes down the slopes
    const at = Math.floor(rand() * (far.length - 1)),
      [x, y] = far[at];
    const long = 10 + rand() * 26,
      gap = 5 + rand() * 16;
    if (y + gap + long * 0.5 < SHORE - 14)
      hatch.push(`M${f(x)} ${f(y + gap)}q${f(long * 0.4)} ${f(long * 0.18)} ${f(long)} ${f(long * 0.5)}`);
  }
  return s(
    "g",
    {},
    s("path", { class: "sc-far", d: `${trace(far)}V${SHORE}H-20Z` }),
    s("path", { class: "sc-pen", d: trace(far) }),
    s("path", { class: "sc-pen thin", d: hatch.join("") }),
    s("path", { class: "sc-near", d: `${trace(near)}V${SHORE}H-20Z` }),
    s("path", { class: "sc-pen", d: trace(near) }),
  );
}

function trees(rand, flat) {
  const tops = [],
    trunks = [];
  for (const [from, to, high0] of [
    [30, 180, 16],
    [470, 560, 13],
    [905, 1130, 26],
    [1230, 1580, 36],
  ]) {
    const tall = high0 * (0.4 + 0.6 * flat);
    let x = from;
    while (x < to) {
      const middle = 1 - Math.abs((x - (from + to) / 2) / ((to - from) / 2)) ** 2,
        r = 5 + rand() * 7;
      const high = tall * (0.35 + 0.65 * middle) * (0.7 + rand() * 0.6);
      if (rand() < 0.22)
        tops.push(
          `M${f(x - r * 0.45)} ${SHORE + 1}Q${f(x - r * 0.7)} ${f(SHORE - high)} ${f(x)} ${f(SHORE - high * 1.7)}Q${f(x + r * 0.7)} ${f(SHORE - high)} ${f(x + r * 0.45)} ${SHORE + 1}Z`,
        );
      else
        tops.push(
          `M${f(x - r)} ${SHORE + 1}C${f(x - r * 1.5)} ${f(SHORE - high * 0.8)} ${f(x - r * 0.4)} ${f(SHORE - high * 1.15)} ${f(x + r * 0.1)} ${f(SHORE - high)}C${f(x + r * 1.1)} ${f(SHORE - high * 1.05)} ${f(x + r * 1.5)} ${f(SHORE - high * 0.5)} ${f(x + r)} ${SHORE + 1}Z`,
        );
      if (rand() < 0.5) trunks.push(`M${f(x)} ${SHORE}v${f(-high * 0.6)}`);
      x += r * (0.9 + rand());
    }
  }
  return s(
    "g",
    {},
    s("path", { class: "sc-tree", d: tops.join("") }),
    s("path", { class: "sc-twig", d: trunks.join("") }),
  );
}

/** Short level strokes, longer and further apart near the watcher. */
export function ripples(rand, count, top, bottom, width = W) {
  const near = [],
    away = [];
  for (let i = 0; i < count; i++) {
    const t = rand() ** 0.8,
      y = top + (bottom - top) * t,
      long = (14 + rand() * 60) * (0.35 + t),
      x = rand() * (width + 60) - 30;
    (t > 0.45 ? near : away).push(
      `M${f(x)} ${f(y)}q${f(long * 0.25)} ${f(-1.2 - 2 * t)} ${f(long * 0.5)} 0t${f(long * 0.5)} 0`,
    );
  }
  return s(
    "g",
    {},
    s("path", { class: "sc-ripple away", d: away.join("") }),
    s("path", { class: "sc-ripple", d: near.join("") }),
  );
}

function light(rand, low, hot) {
  const x = 1125,
    y = low ? 141 : 78,
    r = low ? 21 : 27,
    glade = [];
  for (let i = 0; i < 26; i++) {
    const t = i / 26,
      wide = (12 + 56 * t) * (0.5 + rand() * 0.7),
      side = (rand() - 0.5) * 34 * t;
    glade.push(`M${f(x + side - wide)} ${f(SHORE + 8 + 176 * t ** 1.1)}h${f(wide * 2)}`);
  }
  const rays = [...Array(14).keys()].map((i) => {
    const a = (Math.PI * i) / 7,
      c = Math.cos(a),
      n = Math.sin(a),
      far = r + (i % 2 ? 22 : 30);
    return `M${f(x + (r + 9) * c)} ${f(y + (r + 9) * n)}L${f(x + far * c)} ${f(y + far * n)}`;
  });
  return [
    s(
      "g",
      {},
      hot && s("path", { class: "sc-rays", d: rays.join("") }),
      s("circle", { class: "sc-light", cx: x, cy: y, r }),
      s("circle", { class: "sc-pen", cx: x, cy: y, r }),
    ),
    s("path", { class: "sc-glade", d: glade.join("") }),
  ];
}

/** Long flat drifts of mist that thin out at both ends. */
export function mist(rand, amount, top, bottom, width = W) {
  const layers = [[], [], []];
  for (let i = 0; i < Math.round(54 * amount); i++) {
    const t = rand() ** 1.5,
      long = 120 + rand() * 340,
      x = rand() * (width + 200) - 200;
    const y = top + (bottom - top) * t,
      thick = [7, 4.5, 11][i % 3] * (0.6 + t),
      bend = (rand() - 0.5) * thick;
    layers[i % 3].push(
      `M${f(x)} ${f(y)}C${f(x + long * 0.22)} ${f(y - thick + bend)} ${f(x + long * 0.7)} ${f(y - thick * 0.8)} ${f(x + long)} ${f(y + bend)}C${f(x + long * 0.74)} ${f(y + thick)} ${f(x + long * 0.3)} ${f(y + thick * 0.7 + bend)} ${f(x)} ${f(y)}Z`,
    );
  }
  return s(
    "g",
    { class: "sc-mist" },
    layers.map((d, i) => s("path", { class: `drift drift-${i}`, d: d.join("") })),
  );
}

const depth = (y) => 0.3 + 0.95 * Math.max(0, (y - SHORE) / (H - SHORE));

function settle(person, x, y, extra = "", flip = false, asleep = false) {
  const bird = birdOf(person),
    k = depth(y) * (extra.includes("mine") ? 1.42 : 1.15),
    lift = bird.seat === "fly" && !asleep ? 74 * k : 0;
  const parts = [];
  if (asleep) {
    // resting birds stand on the old jetty
    const deck = bird.base + 2;
    parts.push(
      s("path", {
        class: "sc-post",
        d: `M-6 ${deck + 4}V${deck + 32}M32 ${deck + 4}V${deck + 36}M70 ${deck + 4}V${deck + 32}`,
        "stroke-width": 5,
      }),
      s("path", { class: "sc-deck", d: `M-16 ${deck}H80L84 ${deck + 7}H-20Z` }),
      s("path", { class: "sc-ripple near", d: `M-16 ${deck + 34}q10 -3 20 0t20 0M44 ${deck + 37}q10 -3 20 0t20 0` }),
      birdShape(person, true),
    );
    return s(
      "g",
      {
        class: `sc-bird ${extra}`,
        transform: `translate(${f(x)} ${f(y)}) scale(${f(k)}) translate(-32 ${-(deck + 30)})`,
      },
      parts,
    );
  }
  if (bird.seat === "perch")
    parts.push(
      s("path", {
        class: "sc-post",
        d: `M29 ${bird.base}V${bird.base + 30}M36 ${bird.base}V${bird.base + 30}`,
        "stroke-width": 5,
      }),
    );
  const floor = bird.seat === "perch" ? bird.base + 26 : bird.base;
  if (!lift) {
    parts.push(
      s("path", { class: "sc-ripple near", d: `M4 ${floor + 3}q12 -3 24 0t24 0M14 ${floor + 9}q10 -2 20 0t20 0` }),
    );
    parts.push(
      s(
        "g",
        { class: "sc-ring", transform: `translate(32 ${floor + 2})` },
        s("ellipse", { rx: 30, ry: 7 }),
        s("ellipse", { rx: 30, ry: 7 }),
      ),
    );
  }
  parts.push(birdShape(person));
  return s(
    "g",
    {
      class: `sc-bird ${extra}`,
      transform: `translate(${f(x)} ${f(y - lift)}) scale(${f(flip ? -k : k)} ${f(k)}) translate(-32 ${-floor})`,
    },
    parts,
  );
}

const PLACES = [
  [1010, 214, true],
  [470, 206, false],
  [1235, 262, true],
  [1150, 204, false],
  [300, 262, false],
  [930, 192, true],
  [560, 190, false],
  [1330, 210, true],
  [760, 188, false],
];

/**
 * @param mood working, waiting, off, paused, resting, unable or offline
 * @param fog 0 (clear) to 1 (thick)
 * @param white white swans on the water, for the first page
 */
export function lake({
  mood = "waiting",
  me = null,
  others = [],
  fog = 0.5,
  swan = false,
  white = false,
  hot = false,
  seed = 11,
  low = false,
}) {
  const away = ["off", "paused", "resting", "unable"].includes(mood);
  const alone = mood === "offline";
  return drawing(
    { mood, me: me?.mark, others: others.map((p) => p.mark), fog: Math.round(fog * 8), swan, white, hot, seed, low },
    () => {
      const whites = white
        ? [
            [806, 196, 0.26],
            [950, 240, 0.4],
            [1190, 196, 0.24, true],
            [330, 200, 0.22],
          ]
        : [];
      const rand = dice(seed);
      const [sun, glade] = light(rand, low, hot),
        flat = low ? 0.4 : 1,
        [mx, my] = low ? [838, 262] : [838, 312];
      const flock = alone ? [] : others.slice(0, PLACES.length);
      return s(
        "svg",
        {
          class: `lake is-${mood}`,
          viewBox: low ? `0 114 ${W} 166` : `0 0 ${W} ${H}`,
          preserveAspectRatio: "xMidYMax slice",
          "aria-hidden": true,
          focusable: "false",
        },
        sun,
        hills(rand, flat),
        trees(rand, flat),
        s("rect", { class: "sc-water", x: -20, y: SHORE, width: W + 40, height: H - SHORE + 20 }),
        s("path", { class: "sc-pen", d: `M-20 ${SHORE}H${W + 20}` }),
        glade,
        ripples(rand, 150, SHORE + 8, H + 6),
        !alone && mist(dice(seed + 5), 0.25 + fog, SHORE - 16, H - 90),
        flock.map((person, i) => settle(person, PLACES[i][0], PLACES[i][1], "other", PLACES[i][2])),
        me &&
          (away
            ? s("g", { class: "sc-bank" }, settle(me, mx, my, "mine asleep", false, true))
            : settle(me, mx, my, "mine")),
        alone && s("g", { class: "sc-thick" }, mist(dice(seed + 5), 4.6, SHORE - 66, H - 70)),
        whites.map(([x, y, k, flip]) =>
          s("g", { transform: `translate(${x} ${y}) scale(${flip ? -k : k} ${k})` }, swanShape("white")),
        ),
        swan &&
          s(
            "g",
            { class: "sc-swan" },
            !low && s("path", { class: "sc-ripple near", d: "M560 326q30 -6 60 0t60 0t60 0M590 336q26 -5 52 0t52 0" }),
            s(
              "g",
              { transform: low ? "translate(600 178) scale(.44)" : "translate(566 206) scale(.68)" },
              swanShape("black"),
            ),
          ),
      );
    },
  );
}

/** Reeds stand at both edges whatever the width of the window. */
export function reeds(side, seed = 3, count = 15) {
  return drawing(`reeds ${side} ${seed} ${count}`, () => {
    const rand = dice(seedOf(side) + seed),
      stalks = [],
      blades = [],
      heads = [];
    for (let i = 0; i < count; i++) {
      const x = 8 + rand() * 128,
        tall = 90 + rand() * 170 * (1 - x / 190),
        lean = 8 + rand() * 26,
        top = 280 - tall;
      if (rand() < 0.42) {
        stalks.push(`M${f(x)} 284Q${f(x + 2)} ${f(280 - tall * 0.5)} ${f(x + lean * 0.6)} ${f(top)}`);
        heads.push(`M${f(x + lean * 0.6)} ${f(top + 2)}l${f(-lean * 0.07)} 26`);
      } else {
        blades.push(
          `M${f(x - 3)} 284Q${f(x + 1)} ${f(280 - tall * 0.6)} ${f(x + lean * 1.7)} ${f(top)}Q${f(x + 8)} ${f(280 - tall * 0.5)} ${f(x + 4)} 284Z`,
        );
      }
    }
    return s(
      "svg",
      { class: `reeds reeds-${side}`, viewBox: "0 0 190 280", "aria-hidden": true, focusable: "false" },
      s(
        "g",
        side === "right" ? { transform: "translate(190 0) scale(-1 1)" } : {},
        s("path", { class: "reed-blade", d: blades.join("") }),
        s("path", { class: "reed-stalk", d: stalks.join("") }),
        s("path", { class: "reed-head", d: heads.join("") }),
      ),
    );
  });
}
