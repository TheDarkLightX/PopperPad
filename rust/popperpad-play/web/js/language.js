// The small language that contests and home-made checks are written in, on one card.
import { h } from "./dom.js";
import { fold } from "./ui.js";

const LINES = [
  ["Values", "whole numbers and lists, also lists in lists. No fractions and no texts.", false],
  ["Lines", "= += if elif else while for break continue return assert def"],
  ["Lists", "xs[i] xs[-1] xs[a:b] [x * x for x in xs if x > 2] append pop insert sort index count"],
  ["Ready to use", "len range sorted set reversed enumerate zip sum min max any all abs divmod"],
  ["For numbers", "+ - * // % ** & | ^ gcd isqrt popcount mulmod"],
  ["Luck", "mix(n) looks random and is always the same for the same n.", false],
];

/** A button and what it opens. `name` keeps two of them on one page apart. */
export const language = (name) =>
  fold("language " + name, "What the language can do", () =>
    h(
      "div",
      { class: "note" },
      h(
        "dl",
        { class: "facts" },
        LINES.map(([what, words, code = true]) =>
          h("div", {}, h("dt", {}, what), h("dd", {}, code ? h("code", {}, words) : words)),
        ),
      ),
      h(
        "p",
        { class: "muted" },
        "Everything else is as in Python. Every line and every operation costs a step. Going through a list costs one for each item. When the steps are used up, the program stops without a result.",
      ),
    ),
  );
