// The other drawings: a record that climbs, the round under way, weeks helped, promises, and a circle of them.
import { h, s, drawing } from "./dom.js";
import { app, repaint } from "./app.js";
import { birdShape, who } from "./art.js";
import { many, now, num, when } from "./words.js";

const f = (x) => x.toFixed(1);
export const narrow = () => matchMedia("(max-width: 640px)").matches;
/** One column. The order of the page then follows what a person needs next, not which side it was on. */
export const single = () => matchMedia("(max-width: 1000px)").matches;

/** The record as a rising water line. Each step is one round, with the bird that moved it. */
export function recordLine(map, game) {
  const slim = narrow(),
    W = slim ? 380 : 980,
    H = !map.points?.length ? 200 : slim ? 300 : 360,
    left = 10,
    right = W - 14,
    top = 54,
    floor = H - 34;
  const last = Math.max(game.round, 1),
    span = map.target - map.start || 1,
    label = map.label ?? "";
  const x = (round) => left + 26 + (right - left - 60) * (round / Math.max(last, 1)),
    y = (score) => floor - ((floor - top) * (Math.min(score, map.target) - map.start)) / span;
  const points = map.points ?? [];
  // A bird that got close to the goal early sits where the label would be.
  const early = points.some((point) => x(point.round) < 280 && y(point.score) < top + 60);
  const pic = drawing({ points, slim, last, target: map.target, H }, () => {
    let line = `M${left} ${f(y(map.start))}`;
    for (const point of points)
      line += `H${f(x(point.round) - 9)}C${f(x(point.round) - 2)} ${f(y(point.score) + 14)} ${f(x(point.round) - 5)} ${f(y(point.score))} ${f(x(point.round) + 6)} ${f(y(point.score))}`;
    const end = points.length ? points.at(-1).score : map.start;
    return s(
      "svg",
      {
        class: "record",
        viewBox: `0 0 ${W} ${H}`,
        role: "img",
        "aria-label": `The record went from ${num(map.start)} to ${num(end)}. The goal is ${num(map.target)}${label ? " " + label : ""}.`,
      },
      s("path", { class: "sc-water", d: `${line}H${right}V${H}H${left}Z` }),
      [0.25, 0.5, 0.75].map((t) =>
        s("path", {
          class: "sc-ripple away",
          d: `M${left + 20} ${f(floor + 20 - t * 14)}${Array(Math.floor((right - left) / 90))
            .fill("q14 -3 28 0t28 0m34 0")
            .join("")}`,
        }),
      ),
      s("path", { class: "record-goal", d: `M${left} ${top}H${right}` }),
      s(
        "text",
        { class: "chart-text strong", x: early ? right : left, y: top - 14, "text-anchor": early ? "end" : "start" },
        `The goal: ${num(map.target)} ${label}`,
      ),
      s("path", { class: "record-line", d: `${line}H${right}` }),
      !points.length &&
        s(
          "text",
          { class: "chart-text", x: W / 2, y: (top + floor) / 2, "text-anchor": "middle" },
          "Nobody has moved it yet.",
        ),
      points.map((point, i) => {
        const px = x(point.round),
          py = y(point.score),
          k = slim ? 0.62 : 0.78,
          near = i === points.length - 1 && px > W - 150;
        return s(
          "g",
          {},
          s("g", { transform: `translate(${f(px - 4)} ${f(py - 50 * k)}) scale(${k})` }, birdShape(point.by)),
          (!slim || i === points.length - 1) &&
            s(
              "text",
              {
                class: "chart-text",
                x: f(near ? px - 6 : px + 6),
                y: f(py + 22),
                "text-anchor": near ? "end" : "start",
              },
              point.text ?? num(point.score),
            ),
        );
      }),
    );
  });
  return h(
    "figure",
    { class: "chart" },
    pic,
    h(
      "figcaption",
      {},
      h(
        "ol",
        { class: "moves" },
        [...points]
          .reverse()
          .map((point) =>
            h("li", {}, `Round ${point.round + 1}: `, who(point.by), ` reached ${point.text ?? num(point.score)}.`),
          ),
      ),
    ),
  );
}

/** Where the round stands. The light crosses the sky in real time and stops at real deadlines. */
export function roundClock(game) {
  const steps = game.steps ?? [];
  if (!steps.length || !["open", "closing"].includes(game.state)) return null;
  const t = now(),
    on = steps.findIndex((step) => t >= step.from && t < step.to),
    at = on < 0 ? (t < steps[0].from ? 0 : steps.length - 1) : on;
  const part = Math.max(0, Math.min(1, (t - steps[at].from) / Math.max(1, steps[at].to - steps[at].from)));
  const place = (at + part) / steps.length,
    W = 460,
    angle = Math.PI * (1 - place),
    X = W / 2 + 200 * Math.cos(angle),
    Y = 122 - 96 * Math.sin(angle);
  const pic = drawing(`clock ${place.toFixed(3)} ${steps.length}`, () =>
    s(
      "svg",
      { class: "clock", viewBox: `0 0 ${W} 146`, "aria-hidden": true },
      s("path", { class: "clock-arc", d: "M30 122A200 96 0 0 1 430 122" }),
      s("path", { class: "clock-gone", d: `M30 122A200 96 0 0 1 ${f(X)} ${f(Y)}` }),
      steps.slice(1).map((_, i) => {
        const a = Math.PI * (1 - (i + 1) / steps.length),
          c = Math.cos(a),
          n = Math.sin(a);
        return s("path", {
          class: "clock-tick",
          d: `M${f(W / 2 + 190 * c)} ${f(122 - 90 * n)}L${f(W / 2 + 210 * c)} ${f(122 - 102 * n)}`,
        });
      }),
      s("path", { class: "sc-pen", d: "M6 122H454" }),
      s("path", { class: "sc-ripple", d: "M60 134q16 -3 32 0t32 0m60 4q16 -3 32 0t32 0m70 -4q16 -3 32 0t32 0" }),
      s("circle", { class: "clock-light", cx: f(X), cy: f(Y), r: 13 }),
    ),
  );
  return h(
    "div",
    { class: "clock-box" },
    pic,
    h(
      "ol",
      { class: "steps" },
      steps.map((step, i) =>
        h(
          "li",
          { class: i === at ? "here" : i < at ? "gone" : "", "aria-current": i === at ? "step" : null },
          h("strong", {}, step.name),
          h("span", {}, i < at ? "done" : i === at ? `until ${when(step.to)}` : `from ${when(step.from)}`),
        ),
      ),
    ),
  );
}

/** One mark for each week. No row to keep unbroken, so an empty week is only an empty week. */
export function weeksGrid(weeks) {
  return h(
    "ul",
    { class: "weeks" },
    weeks.map((week) =>
      h(
        "li",
        { class: week.helped ? "helped" : "" },
        h(
          "span",
          { class: "unseen" },
          `${when(week.start)}: ${week.helped ? `helped, ${num(week.units)} units` : "not here"}`,
        ),
      ),
    ),
  );
}

/** You on the left, them on the right. The weight hangs near whoever still owes something. */
export function rope(person, me) {
  const owes = person.owes_me ?? 0,
    owe = person.i_owe ?? 0,
    net = owes - owe,
    most = Math.max(owes, owe, 1),
    lean = Math.max(-1, Math.min(1, net / most));
  return h(
    "div",
    { class: "rope" },
    drawing({ lean, owes, owe, them: person.mark, me: me.mark }, () =>
      s(
        "svg",
        { viewBox: "0 0 300 58", "aria-hidden": true },
        s("path", { class: "rope-line", d: `M50 ${f(26 - lean * 10)}Q150 ${f(48)} 250 ${f(26 + lean * 10)}` }),
        s("g", { transform: `translate(0 ${f(4 - lean * 6)}) scale(.7)` }, birdShape(me)),
        s("g", { transform: `translate(300 ${f(4 + lean * 6)}) scale(-.7 .7)` }, birdShape(person)),
        owes || owe
          ? s("circle", { class: "rope-weight", cx: f(150 + lean * 66), cy: f(37 + Math.abs(lean) * 1.5), r: 8 })
          : null,
      ),
    ),
    h("p", {}, balance(owes, owe)),
  );
}

export const balance = (owes, owe) =>
  owes && owe
    ? [`Owes you `, h("strong", {}, num(owes)), `. You owe `, h("strong", {}, num(owe)), "."]
    : owes
      ? [`Owes you `, h("strong", {}, num(owes)), "."]
      : owe
        ? [`You owe `, h("strong", {}, num(owe)), "."]
        : "Even.";

/** Promises that run in a ring and cancel out. */
export function circleDrawing(circle) {
  const people = [],
    edges = circle.edges ?? [];
  let next = edges[0]?.from;
  for (let i = 0; i < edges.length && next && !people.some((p) => p.id === next.id); i++) {
    people.push(next);
    next = edges.find((edge) => edge.from.id === next.id)?.to;
  }
  const n = people.length || 1,
    R = 88,
    spot = (i) => [160 + R * 1.28 * Math.sin((2 * Math.PI * i) / n), 112 - R * Math.cos((2 * Math.PI * i) / n)];
  return drawing({ circle: circle.ref, state: circle.state, people: people.map((p) => p.mark) }, () =>
    s(
      "svg",
      {
        class: "ring",
        viewBox: "0 0 320 226",
        role: "img",
        "aria-label": `A circle of ${many(n, "promise")}: ${people.map((p) => (p.me ? "you" : p.name)).join(", ")}, and back again.`,
      },
      s("ellipse", { class: "sc-water", cx: 160, cy: 116, rx: 152, ry: 104 }),
      s("path", {
        class: "sc-ripple away",
        d: "M118 104q14 -3 28 0t28 0M136 122q14 -3 28 0t28 0M120 138q14 -3 28 0t28 0",
      }),
      people.map((_, i) => {
        const [ax, ay] = spot(i),
          [bx, by] = spot((i + 1) % n),
          mx = (ax + bx) / 2,
          my = (ay + by) / 2,
          ox = mx + (mx - 160) * 0.34,
          oy = my + (my - 112) * 0.34;
        const near = (px, py, qx, qy, d) => {
          const l = Math.hypot(qx - px, qy - py) || 1;
          return [px + ((qx - px) * d) / l, py + ((qy - py) * d) / l];
        };
        const [sx, sy] = near(ax, ay, ox, oy, 28),
          [ex, ey] = near(bx, by, ox, oy, 30),
          a = Math.atan2(ey - oy, ex - ox);
        return s(
          "g",
          {},
          s("path", {
            class: "ring-arrow",
            d: `M${f(sx)} ${f(sy)}Q${f(ox)} ${f(oy)} ${f(ex)} ${f(ey)}M${f(ex - 9 * Math.cos(a - 0.5))} ${f(ey - 9 * Math.sin(a - 0.5))}L${f(ex)} ${f(ey)}L${f(ex - 9 * Math.cos(a + 0.5))} ${f(ey - 9 * Math.sin(a + 0.5))}`,
          }),
        );
      }),
      people.map((person, i) => {
        const [x, y] = spot(i);
        return s("g", { transform: `translate(${f(x - 20)} ${f(y - 21)}) scale(.64)` }, birdShape(person));
      }),
    ),
  );
}

for (const width of ["(max-width: 640px)", "(max-width: 1000px)"])
  matchMedia(width).addEventListener("change", () => {
    if (app.home) repaint();
  });
