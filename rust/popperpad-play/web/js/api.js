// Talks to the PopperPad program on this computer and to nothing else.
// The session key lives in sessionStorage and travels in a header. There are no cookies.

const KEY = "pp.key";
let key = null;
try {
  key = sessionStorage.getItem(KEY);
} catch {
  /* private window */
}

export const unlocked = () => key !== null;

/** Something went wrong, in words a person can use. */
export class Trouble extends Error {
  constructor(say, act, code, status) {
    super(say);
    Object.assign(this, { say, act, code, status });
  }
}

export async function unlock(ticket) {
  const got = await call("/api/unlock", { ticket });
  key = String(got.key);
  try {
    sessionStorage.setItem(KEY, key);
  } catch {
    /* this tab keeps it in memory */
  }
}

export function lock() {
  key = null;
  try {
    sessionStorage.removeItem(KEY);
  } catch {
    /* nothing stored */
  }
}

/** GET without a body, POST with one. `patience` is in seconds: a check may honestly take a while. */
export async function call(path, body, patience = 20) {
  const headers = key ? { "X-PopperPad": key } : {};
  if (body !== undefined) headers["Content-Type"] = "application/json";
  let answer;
  try {
    answer = await fetch(path, {
      method: body === undefined ? "GET" : "POST",
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      cache: "no-store",
      credentials: "omit",
      redirect: "error",
      signal: AbortSignal.timeout(patience * 1000),
    });
  } catch (error) {
    if (error.name === "TimeoutError")
      throw new Trouble("That took too long, so we stopped waiting.", "Try again", "slow", 0);
    throw new Trouble("PopperPad has stopped on this computer. Nothing is running.", "Open PopperPad again", "gone", 0);
  }
  let value = null;
  try {
    value = scrub(await answer.json());
  } catch {
    /* handled below */
  }
  if (answer.ok && value !== null && typeof value === "object") return value;
  const told = value?.error ?? {};
  if (answer.status === 401) lock();
  throw new Trouble(
    told.say ?? "Something went wrong on this computer. Nothing was sent.",
    told.do ?? null,
    told.code ?? `http-${answer.status}`,
    answer.status,
  );
}

/** Follow the live stream. Calls `hear` for every message. Resolves when the stream ends, for whatever reason. */
export async function listen(hear, opened) {
  const answer = await fetch("/api/stream", {
    headers: { "X-PopperPad": key },
    cache: "no-store",
    credentials: "omit",
    redirect: "error",
  });
  if (!answer.ok || !(answer.headers.get("Content-Type") ?? "").startsWith("text/event-stream"))
    throw new Error("no stream");
  opened();
  const reader = answer.body.pipeThrough(new TextDecoderStream()).getReader();
  let rest = "";
  for (;;) {
    const { value, done } = await reader.read();
    if (done) return;
    rest += value;
    if (rest.length > 1 << 20) throw new Error("stream message is too long");
    const parts = rest.split(/\r?\n\r?\n/);
    rest = parts.pop();
    for (const part of parts) {
      const data = part
        .split(/\r?\n/)
        .filter((line) => line.startsWith("data:"))
        .map((line) => line.slice(5).trimStart())
        .join("\n");
      if (!data) continue;
      try {
        hear(scrub(JSON.parse(data)));
      } catch {
        /* one bad message must not end the stream */
      }
    }
  }
}

// Control characters, marks that change reading direction, invisible characters, and "tag" characters.
const HIDDEN =
  /[\u0000-\u0009\u000B-\u001F\u007F-\u009F\u061C\u115F\u1160\u200B\u200E\u200F\u2028-\u202E\u2060-\u206F\u3164\uFE00-\uFE0E\uFEFF\uFFA0\uFFF9-\uFFFB]|[\u{E0000}-\u{E0FFF}]/gu;
const STACKED = /(\p{M}{3})\p{M}+/gu;
const LONG = {
  name: 40,
  title: 90,
  claim: 400,
  cause: 60,
  unit: 40,
  family: 40,
  pay_text: 160,
  action: 40,
  source: 65536,
  starter: 65536,
  states: 65536,
};

export function tidy(value, most = 4000) {
  const text = value.replace(HIDDEN, "").replace(STACKED, "$1");
  const letters = text.length > most ? [...text] : null;
  return letters && letters.length > most ? letters.slice(0, most - 1).join("") + "…" : text;
}

function scrub(value, name = "", depth = 0) {
  if (typeof value === "string") {
    if (name === "source" || name === "starter")
      return value
        .split("\t")
        .map((part) => tidy(part, LONG[name]))
        .join("    ");
    return tidy(value, LONG[name]);
  }
  if (depth > 24) return null;
  if (Array.isArray(value)) return value.map((item) => scrub(item, name, depth + 1));
  if (value !== null && typeof value === "object") {
    // A picture of kind "text" is a whole program. Cut off, it would be another one.
    const named = (k) => (value.kind === "text" && k === "text" ? "source" : k);
    return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, scrub(v, named(k), depth + 1)]));
  }
  return value;
}
