// Numbers, times and small sentences.

let skew = 0; // the server's clock minus this page's clock, in seconds
export const setNow = (now) => {
  if (Number.isFinite(now)) skew = now - Date.now() / 1000;
};
export const now = () => Date.now() / 1000 + skew;

const grouped = new Intl.NumberFormat("en-GB");
export const num = (value) => (Number.isFinite(value) ? grouped.format(value) : String(value ?? ""));
export const many = (count, one, more = one + "s") => `${num(count)} ${count === 1 ? one : more}`;
export const share = (part, whole) => (whole > 0 ? Math.floor((100 * Math.min(part, whole)) / whole) : 0);

const at = (seconds) => new Date((seconds - skew) * 1000);
const time = new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit" });
const day = new Intl.DateTimeFormat("en-GB", { weekday: "long" });
const date = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short" });
const full = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short", year: "numeric" });

const midnight = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
const daysApart = (a, b) => Math.round((midnight(a) - midnight(b)) / 86_400_000);

export const clock = (seconds) => time.format(at(seconds));

/** "15:20", "tomorrow 09:00", "Thursday 14:00" or "12 Jan". */
export function when(seconds) {
  const there = at(seconds),
    apart = daysApart(there, at(now()));
  if (apart === 0) return time.format(there);
  if (apart === 1) return `tomorrow ${time.format(there)}`;
  if (apart === -1) return `yesterday ${time.format(there)}`;
  if (Math.abs(apart) < 7) return `${day.format(there)} ${time.format(there)}`;
  return (Math.abs(apart) > 300 ? full : date).format(there);
}

export function since(seconds) {
  const there = at(seconds),
    apart = daysApart(at(now()), there);
  if (apart <= 0) return "Since you last looked";
  if (apart === 1) return "Since yesterday";
  return apart < 7 ? `Since ${day.format(there)}` : `Since ${date.format(there)}`;
}

/** A length of time with at most two parts: "2 h 10 min". */
export function span(seconds) {
  const s = Math.max(0, Math.round(seconds));
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min`;
  const hours = Math.floor(m / 60);
  if (hours < 48) return m % 60 ? `${hours} h ${m % 60} min` : `${hours} h`;
  const days = Math.floor(hours / 24);
  return hours % 24 && days < 7 ? `${days} days ${hours % 24} h` : many(days, "day");
}

/** How long a computer works. Nobody knows it to the second, so whole minutes will do. */
export const roughly = (seconds) => span(seconds < 90 ? seconds : Math.round(seconds / 60) * 60);

export const ago = (seconds) => {
  const gone = now() - seconds;
  return gone < 45 ? "just now" : gone < 5400 ? `${Math.max(1, Math.round(gone / 60))} min ago` : when(seconds);
};

export const size = (bytes) =>
  bytes < 1024
    ? `${bytes} B`
    : bytes < 1048576
      ? `${Math.round(bytes / 1024)} KB`
      : `${(bytes / 1048576).toFixed(1)} MB`;

export const hour = (value) => `${String(value).padStart(2, "0")}:00`;

export const PLAY = {
  sweep: { name: "Frontier", line: "Many hands check every patch. Same pay for every checked patch." },
  relay: { name: "Record run", line: "Beat the best known answer. Pay is for how far it moves." },
  duel: { name: "Break it", line: "Prove the claim, or find one case that breaks it." },
  field: { name: "Level Field", line: "Your program against others, with the same number of steps." },
};
export const PHASE = {
  soon: "Opens soon",
  open: "Open now",
  closing: "Closing round",
  done: "Finished",
  stopped: "Stopped",
};
