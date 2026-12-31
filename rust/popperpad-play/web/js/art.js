// The birds. Everybody here is one of eight, in a colour of their own. The black swan is nobody: it is a finding.
import { h, s } from "./dom.js";

// 64 by 64. `base` is where the bird meets the water, the post or the air.
const BIRDS = [
  {
    name: "heron",
    seat: "wade",
    base: 56,
    eye: [46.6, 10.2],
    body: "M34 27.5C41 30 39 41 29.5 44C22 46.4 13 46.6 5 52C9 42.6 17 32.6 26 28.6C29 27.2 31.4 26.8 34 27.5ZM41.4 7.6C45.6 5.6 49 7.6 50.4 10L62.5 13L49.6 13.6C46.6 15.2 42.4 13.6 41 11.2Z",
    lines: [
      ["M32 32C41 31 45.4 26.6 40.6 20.4C37.4 16 38.6 10.8 44 10.4", 4],
      ["M42.6 8.4C38.6 6.6 35 7.4 31.4 10.6", 1.4],
      ["M27 43V60.4M27 60.4H31M31.6 42L34.4 51.4L32.6 60.4H37", 1.6],
    ],
  },
  {
    name: "duck",
    seat: "swim",
    base: 46,
    eye: [48.4, 18.8],
    body: "M4.5 36.6C9 39.6 13 38 18 35C25.6 30.6 34.6 30.8 41 33.4C40.8 29.6 38 27 38.6 21.4C39.4 13.6 48.6 11.4 52.8 17C54.2 18.8 55 20.6 61.6 21.6C62.4 24 59.4 26 55 26C52.4 26.6 52.6 30 53.4 33.6C55.4 43 47.4 48.6 36 48.6H20C11.4 48.6 5.4 44 4.5 36.6Z",
    lines: [],
  },
  {
    name: "grebe",
    seat: "swim",
    base: 46,
    eye: [46, 11.8],
    body: "M6 45C11 38.4 24 36 34 37.2C39.6 37.8 41 34 40.4 28.6C39.8 23 39.4 19.6 40 15.6L34 9.4L40.8 10L39.4 4.4L45.6 8.6C48 8.4 49.4 9.8 50.2 11.6L61.4 14.4L50 15.6C47.6 17.4 46.4 21 47 27C48 36.6 47.4 48.6 34 48.6H18C11.6 48.6 7.6 47.4 6 45Z",
    lines: [],
  },
  {
    name: "kingfisher",
    seat: "perch",
    base: 48,
    eye: [36.6, 17.6],
    body: "M60.6 21.4L42.6 15.8C39.4 9.4 28.8 9 24.4 15.6C17.4 24.6 15.4 35 20 44.4L15.4 57.2L22 56.2L26.4 47.8C36.4 47 42.4 38.6 41.2 27.4C41 25.2 43.4 23.6 46 23.2Z",
    lines: [["M4 50.4C18 48.4 34 50.4 50 47.6", 2.2]],
  },
  {
    name: "owl",
    seat: "perch",
    base: 57,
    eye: null,
    body: "M15.6 9.6L23.4 14.4C28.6 12.2 35.4 12.2 40.6 14.4L48.4 9.6C50.4 17 51.4 26 49.6 36.6C47.8 48.4 41.4 57.6 32 57.6C22.6 57.6 16.2 48.4 14.4 36.6C12.6 26 13.6 17 15.6 9.6ZM24.6 19.4A5.2 5.2 0 1 0 24.6 29.8A5.2 5.2 0 1 0 24.6 19.4ZM39.4 19.4A5.2 5.2 0 1 0 39.4 29.8A5.2 5.2 0 1 0 39.4 19.4ZM32 28.6L29.4 32L32 37L34.6 32Z",
    lines: [],
  },
  {
    name: "curlew",
    seat: "wade",
    base: 56,
    eye: [43, 15],
    body: "M4 34.4C12 30.6 18 25.6 26 24.6C31.4 24 34.6 22.4 35.6 18C36.6 12.6 40.6 9.8 44.6 11.2C53.6 13 60 19.4 61.8 30.4C57.4 22.6 52.4 18.4 46 16.9C44.4 19.6 44.4 24 43.4 28.4C42 36.6 34.6 41.6 26.4 41.4C17.6 41.2 11 36.4 4 34.4Z",
    lines: [["M26 40V50L24 60.4H29M31.6 39.4L33.6 49.6L31.8 60.4H36.6", 1.6]],
  },
  {
    name: "tern",
    seat: "fly",
    base: 50,
    eye: null,
    body: "M2.4 17.6C14 15.4 23.4 20.4 29.4 28.4C33.6 17.4 44.4 7.4 61.4 4.4C53.4 12 47.6 20.4 44 31.2C48 31.4 51 32.6 53.4 34.4L61.6 38.6L52.4 38.6C46.4 41.4 34 43 23.6 41.2L6 50.4L15 40L3.4 38.4C12 38 19 36.4 24 33.8C18.4 26.4 11.6 20.8 2.4 17.6Z",
    lines: [],
  },
  {
    name: "wren",
    seat: "perch",
    base: 57,
    eye: [47.4, 21.6],
    body: "M11.6 7.4L18.6 8.6C19.6 17.4 22.4 24.4 28.4 27.4C33 26 36.4 23 39 20.4C43.4 15.4 51 16.8 53.4 22L61.6 24L53.8 27.2C54.4 38.6 46.4 47.8 34.6 47.4C22.6 47 14.6 38 15.4 27C15.4 20 13 13.6 11.6 7.4Z",
    lines: [["M30.4 46V57.4H35M37.6 46L38.6 57.4H43", 1.7]],
  },
];

export const birdOf = (person) => BIRDS[Math.abs(Math.trunc(person?.mark?.shape ?? 0)) % BIRDS.length] ?? BIRDS[0];
const hueOf = (person) => ((Math.trunc(person?.mark?.hue ?? 200) % 360) + 360) % 360;

/** The drawing alone, as an SVG group. A sleeping bird has its eye shut. */
export function birdShape(person, asleep = false) {
  const bird = birdOf(person);
  return s(
    "g",
    { class: "bird", vars: { "--hue": hueOf(person) } },
    s("path", { class: "bird-body", d: bird.body, "fill-rule": "evenodd" }),
    bird.lines.map(([d, width]) => s("path", { class: "bird-line", d, "stroke-width": width })),
    bird.eye && asleep && s("path", { class: "bird-shut", d: `M${bird.eye[0] - 2.6} ${bird.eye[1]}q2.6 2 5.2 0` }),
    bird.eye && !asleep && s("circle", { class: "bird-eye", cx: bird.eye[0], cy: bird.eye[1], r: 1.7 }),
  );
}

/** A small mark beside a name. It says nothing the name does not, so screen readers skip it. */
export const mark = (person, kind = "") =>
  s("svg", { class: `mark ${kind}`, viewBox: "0 0 64 64", "aria-hidden": true, focusable: "false" }, birdShape(person));

export function who(person, kind = "") {
  if (!person) return h("span", { class: "who" }, "somebody");
  return h(
    "span",
    { class: `who ${kind}` },
    mark(person),
    h("bdi", {}, person.me ? "you" : person.name || "Unnamed bird"),
  );
}

const SWAN =
  "M6 128C17 133 28 130 38 121C54 106 76 92 105 92C134 92 156 107 164 129C177 123 183 112 179 99C173 83 164 66 165 44C166 21 180 10 197 15C206 17 212 23 214 30C209 31 206 35 207 40C198 33 187 35 183 45C178 59 182 76 191 93C202 113 201 136 190 151C182 164 173 170 160 174C140 180 104 180 72 177C32 172 10 152 6 128Z";
const BILL = "M214 30C221 38 227 46 230 57C221 57 211 49 207 40C206 35 209 31 214 30Z";
const CURLS = [
  "M150 112C146 97 131 89 116 93C126 96 131 101 133 110Z",
  "M128 99C122 85 106 79 92 85C102 87 107 91 109 100Z",
  "M104 96C96 84 80 81 68 88C78 89 83 92 86 100Z",
  "M80 104C71 95 57 95 47 103C57 102 62 104 66 111Z",
];
const WING = [
  "M52 128C78 108 112 106 142 122",
  "M42 140C72 122 116 120 150 138",
  "M46 153C80 138 122 138 154 152",
  "M164 129C166 144 160 158 146 166",
];

export function swanShape(kind = "black") {
  return s(
    "g",
    { class: `swan swan-${kind}` },
    CURLS.map((d) => s("path", { class: "swan-body", d })),
    s("path", { class: "swan-body", d: SWAN }),
    kind === "wanted"
      ? null
      : [
          s("path", { class: "swan-bill", d: BILL }),
          s("path", { class: "swan-band", d: "M222.4 40.6C221 45.4 218.6 49 215.6 51" }),
          s("circle", { class: "swan-eye", cx: 200, cy: 25, r: 2 }),
          WING.map((d) => s("path", { class: "swan-wing", d })),
        ],
  );
}

export const swan = (kind = "black", cls = "") =>
  s(
    "svg",
    { class: `swan-mark ${cls}`, viewBox: "0 4 236 178", "aria-hidden": true, focusable: "false" },
    swanShape(kind),
  );

const ICONS = {
  home: "M4 19C8 17.6 16 17.6 20 19M6 14.4L12 9L18 14.4M12 9V4.6M8 16.6V12.6M16 16.6V12.6",
  problems:
    "M4 8.6C7 6.8 9 10.4 12 8.6S17 6.8 20 8.6M4 13C7 11.2 9 14.8 12 13S17 11.2 20 13M8 17.4C9.6 16.4 10.6 18.4 12 17.4S14.6 16.4 16 17.4",
  swaps: "M4 8.4H17M13.6 5L17 8.4L13.6 11.8M20 15.6H7M10.4 12.2L7 15.6L10.4 19",
  library:
    "M12 6.6C9.6 5 6.8 4.8 4 5.4V18C6.8 17.4 9.6 17.6 12 19.2C14.4 17.6 17.2 17.4 20 18V5.4C17.2 4.8 14.4 5 12 6.6ZM12 6.6V19",
  you: "M5 19.4C6.4 15.4 9 14 12 14S17.6 15.4 19 19.4M12 11.4A3.6 3.6 0 1 0 12 4.2A3.6 3.6 0 1 0 12 11.4Z",
  pause: "M8.6 5.4V18.6M15.4 5.4V18.6",
  play: "M8 5.4L18.4 12L8 18.6Z",
  down: "M6.6 9.6L12 15L17.4 9.6",
  check: "M5 12.8L10 17.6L19.4 6.8",
  cross: "M6.6 6.6L17.4 17.4M17.4 6.6L6.6 17.4",
  minus: "M6 12H18",
  ring: "M12 4.8A7.2 7.2 0 1 0 12 19.2A7.2 7.2 0 1 0 12 4.8Z",
  copy: "M8.6 8.6V4.8H19.2V15.4H15.4M4.8 8.6H15.4V19.2H4.8Z",
  warn: "M12 5L20 19H4ZM12 10.4V14M12 16.4V16.6",
  up: "M12 19V5.4M6.6 10.4L12 5L17.4 10.4",
};

export const icon = (name, cls = "") =>
  s(
    "svg",
    { class: `icon ${cls}`, viewBox: "0 0 24 24", "aria-hidden": true, focusable: "false" },
    s("path", { d: ICONS[name] ?? ICONS.ring }),
  );

/** Steady made-up numbers for drawing. The same picture every time. */
export function dice(seed) {
  let a = 0x9e3779b9 ^ seed;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export const seedOf = (text) => [...String(text)].reduce((sum, c) => (Math.imul(sum, 31) + c.codePointAt(0)) | 0, 7);
