// Draws an answer. Every size is limited here, because the picture comes from a stranger's work.
import { h, s, drawing } from "./dom.js";
import { num, many } from "./words.js";

const list = (value, most) => (Array.isArray(value) ? value.slice(0, most) : []);
const whole = (value) => (Number.isFinite(value) ? value : 0);
const f = (x) => x.toFixed(1);

export function picture(pic, name = "") {
  if (!pic || typeof pic !== "object") return null;
  const make = { grid, bars, graph, path, text }[pic.kind];
  if (!make) return null;
  let node = null;
  try {
    node = make(pic);
  } catch {
    return null;
  }
  return (
    node &&
    h(
      "figure",
      { class: `answer ${pic.kind}` },
      node,
      (pic.note || name) && h("figcaption", { class: "muted" }, pic.note || name),
    )
  );
}

const tone = (value) => Math.max(0, Math.min(5, Math.trunc(whole(value))));

function grid(pic) {
  const nested = Array.isArray(pic.cells?.[0]) || Array.isArray(pic.grid);
  const lines = nested ? list(pic.grid ?? pic.cells, 80).map((row) => list(row, 80)) : [];
  const cols = nested ? Math.max(...lines.map((row) => row.length), 1) : Math.min(80, Math.max(1, whole(pic.cols)));
  const flat = nested
      ? lines.flatMap((row) => [...row, ...Array(cols - row.length).fill(null)])
      : list(pic.cells, 6400),
    count = Math.ceil(flat.length / cols);
  const cell = 24;
  return drawing({ pic }, () =>
    s(
      "svg",
      {
        class: "grid",
        viewBox: `0 0 ${cols * cell + 2} ${count * cell + 2}`,
        role: "img",
        "aria-label": `A table with ${many(count, "row")} and ${many(cols, "column")}`,
        vars: { "--cols": cols },
      },
      flat.map((value, i) =>
        value === null
          ? null
          : s(
              "g",
              { transform: `translate(${(i % cols) * cell + 1} ${Math.floor(i / cols) * cell + 1})` },
              s("rect", { class: `cell tone-${tone(value)}`, width: cell - 2, height: cell - 2, rx: 4 }),
              cols <= 30 &&
                s(
                  "text",
                  { class: `cell-text tone-${tone(value)}`, x: cell / 2 - 1, y: cell / 2 + 4, "text-anchor": "middle" },
                  pic.names?.[value] ?? String(value),
                ),
            ),
      ),
    ),
  );
}

/** Plain bars, or bars made of pieces that fill up to a limit. */
function bars(pic) {
  const rows = list(pic.bars, 60).map((bar) => list(Array.isArray(bar) ? bar : [bar], 200).map(whole)),
    sums = rows.map((row) => row.reduce((a, b) => a + Math.abs(b), 0));
  const most = Math.max(whole(pic.limit), ...sums, 1),
    limit = whole(pic.limit);
  if (!limit && !pic.label && rows.every((row) => row.length === 1))
    return columns(
      rows.map((row) => row[0]),
      most,
      pic,
    );
  return h(
    "ol",
    { class: "packs", "data-many": rows.length > 14 ? "yes" : null, "aria-label": `${many(rows.length, "bar")}` },
    rows.map((row, i) =>
      h(
        "li",
        {},
        pic.label && h("span", { class: "pack-name" }, `${pic.label} ${i + 1}`),
        h(
          "span",
          { class: "pack" },
          row.map((part, j) =>
            h(
              "span",
              { class: `piece p${j % 3}`, vars: { "--part": Math.abs(part) / most } },
              limit && part / most > 0.09 ? num(part) : "",
            ),
          ),
          limit > 0 && h("span", { class: "pack-limit", vars: { "--at": limit / most } }),
        ),
        h("span", { class: "pack-sum" }, limit ? `${num(sums[i])} of ${num(limit)}` : num(sums[i])),
      ),
    ),
  );
}

function columns(values, most, pic) {
  const wide = 30,
    tall = 130,
    up = values.some((v) => v < 0) ? tall / 2 : tall,
    k = (up - 8) / most;
  return drawing({ pic }, () =>
    s(
      "svg",
      {
        class: "columns",
        viewBox: `0 0 ${values.length * wide + 4} ${tall + 24}`,
        role: "img",
        "aria-label": `Bars: ${values.join(", ")}`,
        vars: { "--cols": values.length },
      },
      values.map((v, i) =>
        s(
          "g",
          {},
          s("rect", {
            class: "column",
            x: i * wide + 5,
            y: f(v < 0 ? up + 18 : up + 18 - v * k),
            width: wide - 8,
            height: f(Math.max(1.5, Math.abs(v) * k)),
            rx: 3,
          }),
          values.length <= 30 &&
            s(
              "text",
              {
                class: "chart-text small",
                x: i * wide + wide / 2 + 1,
                y: f(v < 0 ? up + 14 : up + 12 - v * k),
                "text-anchor": "middle",
              },
              String(v),
            ),
        ),
      ),
      s("path", { class: "sc-pen", d: `M0 ${up + 18}H${values.length * wide + 4}` }),
    ),
  );
}

function graph(pic) {
  const n = Math.min(200, Math.max(0, whole(pic.n ?? pic.nodes?.length ?? pic.points?.length))),
    R = 150;
  const spot = (i) => {
    const p = pic.points?.[i];
    return p
      ? [30 + 300 * whole(p[0]), 30 + 300 * whole(p[1])]
      : [180 + R * Math.sin((2 * Math.PI * i) / n), 180 - R * Math.cos((2 * Math.PI * i) / n)];
  };
  const lines = list(pic.edges, 4000).filter(
    (edge) => Array.isArray(edge) && edge.every((v) => Number.isInteger(v) && v >= 0 && v < n),
  );
  return drawing({ pic }, () =>
    s(
      "svg",
      {
        viewBox: "0 0 360 360",
        role: "img",
        "aria-label": `${many(n, "point")} joined by ${many(lines.length, "line")}`,
      },
      s("path", {
        class: "graph-line",
        d: lines
          .map(([a, b]) => {
            const [x, y] = spot(a),
              [u, v] = spot(b);
            return `M${f(x)} ${f(y)}L${f(u)} ${f(v)}`;
          })
          .join(""),
      }),
      [...Array(n).keys()].map((i) => {
        const [x, y] = spot(i),
          colour = pic.colours?.[i] ?? pic.colors?.[i];
        return s(
          "g",
          {},
          s("circle", { class: `node tone-${tone(colour)}`, cx: f(x), cy: f(y), r: n > 60 ? 4 : 9 }),
          n <= 60 &&
            colour != null &&
            s(
              "text",
              { class: `cell-text tone-${tone(colour)}`, x: f(x), y: f(y + 3.5), "text-anchor": "middle" },
              String(colour),
            ),
        );
      }),
    ),
  );
}

/** Marks on a ruler, or a walk through points. */
function path(pic) {
  if (pic.marks) {
    const marks = list(pic.marks, 200).map(whole),
      long = Math.max(whole(pic.length), ...marks, 1);
    return drawing({ pic }, () =>
      s(
        "svg",
        {
          class: "ruler",
          viewBox: "0 0 640 76",
          role: "img",
          "aria-label": `A ruler with marks at ${marks.join(", ")}`,
        },
        s("rect", { class: "ruler-wood", x: 6, y: 20, width: 628, height: 34, rx: 5 }),
        marks.map((mark, i) => {
          const x = 14 + (612 * mark) / long;
          return s(
            "g",
            {},
            s("path", { class: "ruler-mark", d: `M${f(x)} 14V54` }),
            (marks.length < 14 || i % 2 === 0) &&
              s("text", { class: "chart-text", x: f(x), y: i % 2 ? 10 : 72, "text-anchor": "middle" }, String(mark)),
          );
        }),
      ),
    );
  }
  const points = list(pic.points, 2000).map((p) => [whole(p[0]), whole(p[1])]);
  if (!points.length) return null;
  const xs = points.map((p) => p[0]),
    ys = points.map((p) => p[1]),
    x0 = Math.min(...xs),
    y0 = Math.min(...ys),
    k = 300 / Math.max(Math.max(...xs) - x0, Math.max(...ys) - y0, 1);
  const at = ([x, y]) => [30 + (x - x0) * k, 330 - (y - y0) * k],
    kinds = [...String(pic.kinds ?? pic.labels ?? "")];
  return drawing({ pic }, () =>
    s(
      "svg",
      { viewBox: "0 0 360 360", role: "img", "aria-label": `A path through ${many(points.length, "point")}` },
      s("path", {
        class: "graph-line bold",
        d: points.map((p, i) => `${i ? "L" : "M"}${at(p).map(f).join(" ")}`).join(""),
      }),
      points.length < 200 &&
        points.map((p, i) =>
          s("circle", {
            class: `node tone-${kinds[i] === "H" ? 3 : 0}`,
            cx: f(at(p)[0]),
            cy: f(at(p)[1]),
            r: Math.min(9, k * 0.3),
          }),
        ),
    ),
  );
}

const text = (pic) =>
  h("pre", { class: "said", tabindex: 0 }, String(pic.text ?? list(pic.lines, 200).join("\n")).slice(0, 8000));
