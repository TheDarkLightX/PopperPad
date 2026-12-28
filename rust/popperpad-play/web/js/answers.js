// How a person writes down an answer for each kind of problem. A kind that is not listed takes plain numbers.

const ROW = { hint: "The whole row, with 1 for plus and -1 for minus. Like: 1, 1, 1, -1, 1" };
const FORMS = {
  golomb: { hint: "The marks from left to right, beginning with 0. Like: 0, 1, 4, 9" },
  "covering-array": {
    hint: "One test on each line: the position of every setting, counted from 0. Like: 0, 1, 2, 0",
  },
  "covering-library": {
    hint: "One test on each line: the position of every setting, counted from 0. Like: 0, 1, 2, 0",
  },
  labs: ROW,
  "labs-starts": ROW,
  colouring: { hint: "The colour of every point in order, counted from 0. Like: 0, 1, 0, 2" },
  "sorting-network": { hint: "The pairs that are compared, in order, one pair on each line. Like: 0, 1" },
  proof: { hint: "Metamath source with a proof for each goal.", source: true },
  "constant-weight-code": {
    hint: "One word on each line: the places of its ones, counted from 0. Like: 0, 3, 5",
  },
  magma: {
    hint: "A table on which the first law holds and the second fails. Row a, column b is a ◇ b, and things are counted from 0. Like, on two lines: 0, 0 and 1, 1",
  },
  matmul: {
    hint: "All products in one list, each as [U, V, W], where U, V and W are lists of numbers. Square brackets around everything.",
  },
  sat: {
    hint: "One number for each variable: 3 means that variable 3 is true, -3 that it is false. Like: 1, -2, 3",
    make: (numbers) => (Array.isArray(numbers) ? { assignment: numbers.flat() } : numbers),
    proof: "A refutation in the LRAT form, as solvers write it.",
  },
  pocket: { hint: "The host's own check reads it, so the description should say how it looks." },
};
const PLAIN = { hint: "Numbers with commas between them. Rows go on lines of their own." };

export const formOf = (family) => FORMS[family] ?? PLAIN;

/** Reads what a person would type: JSON, or plain numbers with spaces, commas and new lines. */
export function readAnswer(text) {
  const trimmed = text.trim();
  if (!trimmed) throw new Error("Write an answer first.");
  try {
    return JSON.parse(trimmed);
  } catch {
    /* perhaps plain numbers */
  }
  const lines = trimmed.split(/\n+/).map((line) =>
    line
      .trim()
      .replace(/^[[(]|[\])],?$/g, "")
      .split(/[\s,;]+/)
      .filter(Boolean)
      .map(Number),
  );
  if (lines.flat().some((n) => !Number.isSafeInteger(n)))
    throw new Error("We couldn't read that. Write whole numbers with commas between them.");
  return lines.length === 1 ? lines[0] : lines;
}

/** The body of a request that hands in what was typed. Source text goes as it is, and the server reads it. */
export function sent(family, text, proof = false) {
  if (!formOf(family).source) return { answer: answerFrom(family, text, proof) };
  if (!text.trim()) throw new Error("Paste the source first.");
  return { source: text.replace(/\r\n?/g, "\n") };
}

/** The answer as the check wants it. */
function answerFrom(family, text, proof = false) {
  if (proof) {
    if (!text.trim()) throw new Error("Paste the proof first.");
    return { proof: text.trim() + "\n" };
  }
  const value = readAnswer(text);
  return formOf(family).make?.(value) ?? value;
}
