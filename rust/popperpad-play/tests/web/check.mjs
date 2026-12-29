// Opens the page in a real browser against the real local server with sample data, and tries to break it.
//
// tests/web.rs runs this and keeps the servers. A server is in one state at a time, so each has its own queue of jobs.
// This prints one line of JSON for each finished job, and one to ask for something: a server in another state, or a
// code. The answers come in on the standard input. The status is 1 if any job failed.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { createInterface } from "node:readline";

// Unlike an import, this also finds a playwright that is installed for the whole computer.
const { chromium } = createRequire(import.meta.url)("playwright");

const waiting = [];
createInterface({ input: process.stdin }).on("line", (line) => waiting.shift()(JSON.parse(line)));
/** Answers come in the order of the questions. */
const ask = (question) =>
  new Promise((answered) => {
    waiting.push(answered);
    console.log(JSON.stringify(question));
  });

const ME = "201c" + "5b".repeat(30); // the person in the sample data
const NEVER =
  /\b(wallets?|tokens?|stak(e|es|ing)|mining|miners?|nodes?|blockchains?|seed phrases?|nonces?|hash(es)?|undefined|NaN|null|\[object)\b/i;
const HIDDEN = /[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u200b\u200e\u200f\u202a-\u202e\u2060-\u2069\ufeff]/;
const PAGES = [
  "home",
  "problems",
  "problems/fractions",
  "problems/goldbach",
  "problems/tests",
  "problems/pulse",
  "problems/ruler",
  "problems/order",
  "problems/vans",
  "problems/even",
  "problems/new",
  "puzzle",
  "puzzle/look",
  "swaps",
  "library",
  "you",
  "you/words",
  "you/restore",
  "start",
];
const HEADINGS = {
  off: /^Ready when you are\.$/,
  working: /^Your computer is helping\.$/,
  waiting: /^On, but nothing to do yet\.$/,
  paused: /^Paused until (tomorrow )?\d\d:\d\d\.$/, // it may be late in the evening
  resting: /^Resting: 58 °C\. Your limit is 53 °C\.$/,
  battery: /^Resting\. You're on battery\.$/,
  unable: /^This computer can't run jobs\. You still can\.$/,
  offline: /^You're offline\.$/,
  trouble: /^On, but nothing to do yet\.$/,
  find: /^Your computer is helping\.$/,
  alone: /^On, but nothing to do yet\.$/,
  backup: /^Your computer is helping\.$/,
};

const jobs = [];
const job = (name, run, options = {}) => jobs.push({ name, run, ...options });

/** A fresh browser window on server `app` in `state`. Anything the browser complains about fails the job. */
async function open(
  { browser, app },
  state,
  { width = 1280, height = 800, night = false, still = false, begun = true, ticket = true, hash = "" } = {},
) {
  const { link } = await ask({ app, state });
  const url = link.split("#")[0];
  const context = await browser.newContext({
    viewport: { width, height },
    colorScheme: night ? "dark" : "light",
    reducedMotion: still ? "reduce" : "no-preference",
  });
  context.setDefaultTimeout(25_000); // a loaded machine is slow, not wrong
  const page = await context.newPage();
  page.complaints = [];
  page.sent = [];
  page.on("console", (line) => {
    if (["error", "warning"].includes(line.type())) page.complaints.push(line.text());
  });
  page.on("pageerror", (error) => page.complaints.push(error.stack));
  page.on("request", (request) => {
    if (!request.url().startsWith(url)) page.complaints.push(`asked another address: ${request.url()}`);
    if (request.method() === "POST")
      page.sent.push([new URL(request.url()).pathname, JSON.parse(request.postData() || "{}")]);
  });
  await page.addInitScript(
    (me) => {
      window.broken = [];
      document.addEventListener("securitypolicyviolation", (event) =>
        window.broken.push(`${event.violatedDirective} ${event.blockedURI}`),
      );
      if (me) localStorage.setItem("pp.begun", me);
    },
    begun ? ME : null,
  );
  await page.goto(ticket ? link : url);
  await page.waitForSelector("#title");
  if (hash) await visit(page, hash);
  return page;
}

async function visit(page, hash) {
  await page.evaluate((to) => {
    location.hash = "#/" + to;
  }, hash);
  await arrived(page, hash);
}

/** The new place is on screen and nothing in it is still on its way. */
const arrived = async (page, hash) => {
  await page.waitForFunction(
    (to) => document.querySelector("main")?.dataset.key.startsWith(`#/${to}|`) && !document.querySelector(".coming"),
    hash,
  );
  await settled(page);
};
/** Drawing waits for the next frame, so ask again until the answer is the expected one. */
async function until(ask, wanted, why) {
  for (let i = 0; i < 40 && String(await ask()) !== String(wanted); i++)
    await new Promise((next) => setTimeout(next, 50));
  assert.equal(await ask(), wanted, why);
}
/** `text` is on the page, not only spoken. */
const said = (page, text) => page.locator("main, #toasts, .banner").getByText(text).first().waitFor();
const settled = (page) =>
  page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
const heading = (page) => page.locator("#title").innerText();
const close = async (page, { allow = null } = {}) => {
  const broken = await page.evaluate(() => window.broken);
  assert.deepEqual(broken, [], "the content policy was violated");
  assert.deepEqual(
    page.complaints.filter((line) => !allow?.test(line)),
    [],
    "the browser complained",
  );
  // A request that a check answers itself may still be on its way, and the page asks again whenever it likes.
  for (const open of page.context().pages()) await open.unrouteAll({ behavior: "ignoreErrors" });
  await page.context().close();
};

/** What has to hold for every page in every state. */
async function sound(page, where) {
  const found = await page.evaluate(() => {
    const seen = (node) => node.checkVisibility({ visibilityProperty: true }) && !node.closest(".unseen, .skip");
    const name = (node) =>
      node.getAttribute("aria-label") ||
      node.labels?.[0]?.innerText ||
      node.innerText ||
      document.getElementById(node.getAttribute("aria-labelledby"))?.innerText ||
      node.getAttribute("title") ||
      "";
    const active = [...document.querySelectorAll("a, button, input, select, textarea, summary, [tabindex='0']")].filter(
      seen,
    );
    const ids = [...document.querySelectorAll("[id]")].map((node) => node.id);
    return {
      wide: document.documentElement.scrollWidth - innerWidth,
      text: document.body.innerText,
      titles: document.querySelectorAll("h1").length,
      main: document.querySelectorAll("main").length,
      nameless: active.filter((node) => !name(node).trim()).map((node) => node.outerHTML.slice(0, 120)),
      small: active
        .filter((node) => {
          const box = node.getBoundingClientRect();
          return (
            !["checkbox", "radio"].includes(node.type) &&
            Math.min(box.width, box.height) < 24 &&
            !node.closest("p, li, h3, label")
          );
        })
        .map((node) => node.outerHTML.slice(0, 120)),
      twice: ids.filter((id, i) => ids.indexOf(id) !== i),
      styled: document.querySelectorAll("[onclick], script:not([src])").length,
      skipped: [...document.querySelectorAll("h1, h2, h3, h4")]
        .map((node) => Number(node.tagName[1]))
        .filter((level, i, all) => i && level > all[i - 1] + 1).length,
    };
  });
  assert.ok(found.wide <= 0, `${where}: ${found.wide} pixels too wide`);
  assert.equal(found.titles, 1, `${where}: one main heading`);
  assert.equal(found.main, 1, `${where}: one main part`);
  assert.deepEqual(found.nameless, [], `${where}: controls without a name`);
  assert.deepEqual(found.small, [], `${where}: controls under 24 pixels`);
  assert.deepEqual(found.twice, [], `${where}: ids used twice`);
  assert.equal(found.styled, 0, `${where}: inline code`);
  assert.equal(found.skipped, 0, `${where}: a heading level was skipped`);
  assert.doesNotMatch(found.text, NEVER, `${where}: a word that must not be on screen`);
  assert.doesNotMatch(found.text, HIDDEN, `${where}: hidden characters`);
}

// ---- the first minute

job("first minute: catch a mistake, say yes, see the first job", async (at) => {
  const start = Date.now(),
    page = await open(at, "first", { begun: false });
  assert.equal(await heading(page), "Can you catch a mistake?");
  assert.match(await page.locator("main").innerText(), /3² \+ 8² = 65[\s\S]*3 × 3 is 9\. 8 × 8 is 64\./);
  await page.getByRole("button", { name: "It's wrong" }).click();
  await page.getByRole("heading", { name: "You caught it." }).waitFor();
  assert.equal(await page.evaluate(() => document.activeElement.id), "title", "focus follows the page");
  await page.getByRole("button", { name: "Let my computer help too" }).click();
  await page.getByRole("heading", { name: "Before your computer helps" }).waitFor();
  await page.getByText("starting with").waitFor(); // the list of games may arrive after the heading
  assert.deepEqual(
    page.sent.filter(([path]) => path === "/api/helper"),
    [],
    "nothing was switched on before the yes",
  );
  const said = await page.locator("main").innerText();
  for (const line of [
    "check small maths jobs",
    "starting with Fractions all the way to ten million from Quiet Heron",
    "cannot open files",
    "whenever it runs on battery",
    "53 °C",
    "of your 8 cores",
    "a little electricity",
    "your network address",
    "It stops when you close this page",
  ])
    assert.ok(said.includes(line), line);
  assert.match(await page.locator("main details").textContent(), /It has no internet/, "what really holds a job in");
  const [yes, no] = await Promise.all(
    ["Turn on helping", "Not now"].map((name) =>
      page.getByRole("button", { name }).evaluate((node) => {
        const s = getComputedStyle(node);
        return [s.backgroundColor, s.borderColor, s.fontWeight, s.fontSize].join();
      }),
    ),
  );
  assert.equal(yes, no, "yes and no look the same");
  await page.getByRole("group", { name: "Cores" }).getByRole("button", { name: "More" }).click();
  await page.getByLabel("Quiet hours start").selectOption("21");
  await page.getByRole("button", { name: "Turn on helping" }).click();
  await page.getByRole("heading", { name: "First one done." }).waitFor();
  assert.deepEqual(
    page.sent.filter(([path]) => path === "/api/helper").map(([, body]) => body),
    [
      {
        limits: {
          cores: 2,
          celsius: 53,
          quiet: [21, 8],
          battery: false,
          share: 80,
          keep_going: false,
          unwatched: false,
        },
      },
      { on: true },
    ],
  );
  const told = page.sent.map(([path]) => path);
  assert.deepEqual(
    page.sent[told.indexOf("/api/games/fractions/join")]?.[1],
    { shards: 4 },
    "it takes part in what was named",
  );
  assert.ok(told.indexOf("/api/games/fractions/join") > told.lastIndexOf("/api/helper"), "and only after the yes");
  assert.match(await page.locator(".first-done").innerText(), /13 is the smallest number that fits/);
  assert.doesNotMatch(await page.locator(".first-done").innerText(), /Practice/);
  await page.getByRole("button", { name: "What's next?" }).click();
  await until(() => page.locator(".first-done").count(), 0);
  assert.ok(Date.now() - start < 60_000);
  await close(page);
});

job("first minute: the wrong answer, and by hand", async (at) => {
  const page = await open(at, "first", { begun: false, width: 390, height: 844 });
  await page.getByRole("button", { name: "It's right" }).click();
  await page.getByRole("heading", { name: "Look again." }).waitFor();
  assert.match(await page.locator("main").innerText(), /9 \+ 64 is 73, not 65\. Easy to miss, and that's the point\./);
  await page.getByRole("button", { name: "I'd rather check by hand" }).click();
  await page.getByRole("heading", { name: "By hand" }).waitFor();
  assert.deepEqual(
    page.sent.filter(([path]) => path === "/api/helper"),
    [],
  );
  await page.reload();
  await page.getByRole("heading", { name: "By hand" }).waitFor();
  await close(page);
});

job("first minute: practice is called practice", async (at) => {
  const page = await open(at, "first-practice", { begun: false });
  await page.getByRole("button", { name: "It's wrong" }).click();
  await page.getByRole("button", { name: "Let my computer help too" }).click();
  await page.getByRole("button", { name: "Turn on helping" }).click();
  await said(page, "Practice: this one is already settled.");
  await close(page);
});

job("first minute: a computer that cannot run jobs still has a way in", async (at) => {
  const page = await open(at, "first-unable", { begun: false });
  await page.getByRole("button", { name: "It's wrong" }).click();
  await page.getByRole("button", { name: "Let my computer help too" }).click();
  await page.getByRole("heading", { name: "This computer can't run jobs right now." }).waitFor();
  await page.getByRole("button", { name: "Show me a puzzle" }).click();
  await page.getByLabel("A number from 1 to 60").fill("7");
  await page.getByRole("button", { name: "Check it" }).click();
  await said(page, "You found it.");
  await close(page);
});

// ---- every state and every page

for (const [state, title] of Object.entries(HEADINGS)) {
  job(`home when ${state}`, async (at) => {
    for (const size of [
      { width: 1280, height: 800 },
      { width: 320, height: 700, night: true },
    ]) {
      const page = await open(at, state, { ...size, hash: "home" });
      assert.match(await heading(page), title);
      await sound(page, `${state} at ${size.width}`);
      const switches = await page.getByRole("switch").count(),
        on = switches ? await page.getByRole("switch").getAttribute("aria-checked") : null;
      assert.equal(on, state === "unable" ? null : String(!["off", "paused"].includes(state)));
      if (state === "find") {
        await page.getByRole("heading", { name: "You caught a mistake nobody else had." }).waitFor();
        await page.getByRole("button", { name: "Lovely" }).click();
        await page.reload();
        await page.waitForSelector("#title");
        await settled(page);
        assert.equal(await page.locator(".find-panel").count(), 0, "shown once");
      }
      if (state === "trouble")
        await page.getByRole("heading", { name: "That job stopped. Nothing was sent." }).waitFor();
      await close(page);
    }
  });
}

for (const width of [320, 390, 1280]) {
  job(`every page at ${width}`, async (at) => {
    const page = await open(at, "working", { width, height: 800, night: width === 390 });
    for (const path of PAGES) {
      await visit(page, path);
      await sound(page, `${path} at ${width}`);
    }
    await close(page);
  });
}

job("a new person's empty pages", async (at) => {
  const page = await open(at, "off", { width: 390, height: 844 });
  for (const path of ["home", "problems/fractions", "swaps", "you"]) {
    await visit(page, path);
    await sound(page, `${path} when new`);
  }
  await close(page);
});

job("a server that sends only what the contract promises", async (at) => {
  const page = await open(at, "bare", { width: 390, height: 844 });
  for (const path of PAGES) {
    await visit(page, path);
    await sound(page, `${path} when bare`);
    assert.doesNotMatch(await page.locator("main").innerText(), /couldn't draw/, path);
  }
  await close(page);
});

job("a computer without a thermometer helps only when its owner says so", async (at) => {
  const page = await open(at, "unable");
  await page.getByRole("button", { name: "Help anyway, gently" }).click();
  await page.getByRole("heading", { name: "Before your computer helps" }).waitFor();
  assert.deepEqual(
    page.sent.at(-1),
    ["/api/helper", { limits: { unwatched: true } }],
    "nothing runs before the second yes",
  );
  await said(page, "never for heat, because this computer doesn't tell its temperature");
  await page.getByRole("button", { name: "Turn on helping" }).click();
  await page.getByRole("heading", { name: /helping|nothing to do/ }).waitFor();
  await close(page);
});

job("a practice pond says so on every page", async (at) => {
  const page = await open(at, "pond");
  for (const path of ["home", "problems", "swaps", "library", "you"]) {
    await visit(page, path);
    await said(page, "This is a practice pond.");
  }
  await close(page);
});

// ---- strangers

job("hostile text stays text", async (at) => {
  const page = await open(at, "hostile", { width: 390, height: 844 });
  for (const path of ["problems", "problems/hostile", "swaps", "library"]) {
    await visit(page, path);
    await sound(page, path);
    const found = await page.evaluate(() => ({
      ran: window.pwned,
      images: document.querySelectorAll("img, script:not([src])").length,
      text: document.body.innerText,
      longest: Math.max(
        ...[...document.querySelectorAll(".who bdi, h1 bdi, h3 bdi")].map((node) => [...node.innerText].length),
      ),
    }));
    assert.equal(found.ran, undefined);
    assert.equal(found.images, 0);
    assert.ok(found.text.includes("<img src=x"), `${path}: shown as plain text`);
    assert.ok(found.longest <= 90, `${path}: names and titles are cut short`);
    assert.doesNotMatch(found.text, /\p{M}{4}/u, `${path}: no towers of accents`);
  }
  await close(page);
});

// ---- lock, loss and the live stream

job("the locked page, the printed code and the one-use link", async (at) => {
  const page = await open(at, "working", { ticket: false });
  const { code } = await ask({ app: at.app });
  assert.equal(await heading(page), "This page is locked.");
  await sound(page, "locked");
  await page.getByLabel("Code").fill(code.slice(0, 4));
  await page.getByRole("button", { name: "Unlock" }).click();
  await said(page, "The code has 8 letters and numbers");
  await page.getByLabel("Code").fill("AAAA-AAAA");
  await page.getByRole("button", { name: "Unlock" }).click();
  await said(page, "That is not the code. 4 tries are left.");
  await page.getByLabel("Code").fill(code.toLowerCase());
  await page.keyboard.press("Enter");
  await page.getByRole("heading", { name: "Your computer is helping." }).waitFor();
  await close(page, { allow: /401/ });
  const linked = await open(at, "working");
  assert.equal(new URL(linked.url()).hash, "", "the ticket has left the address bar");
  assert.equal(await linked.evaluate(() => document.cookie), "");
  await linked.route("**/api/home", (route) =>
    route.fulfill({
      status: 401,
      json: { error: { say: "This page is locked. Open PopperPad again.", do: null, code: "locked" } },
    }),
  );
  await linked.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await linked.getByRole("heading", { name: "This page is locked." }).waitFor();
  await close(linked, { allow: /401/ });
});

job("when PopperPad stops, the page says so and recovers", async (at) => {
  const page = await open(at, "working");
  await page.route("**/api/**", (route) => route.abort());
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await said(page, "PopperPad has stopped on this computer.");
  await page.unroute("**/api/**");
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await page.waitForFunction(() => !document.querySelector(".banner"));
  await close(page, { allow: /ERR_FAILED/ });
});

job("changes arrive by stream, and by asking when there is no stream", async (at) => {
  const live = await open(at, "working");
  await live.waitForFunction(() => performance.getEntriesByType("resource").length > 0);
  await ask({ app: at.app, state: "resting" });
  await live.getByRole("heading", { name: /^Resting/ }).waitFor({ timeout: 2500 });
  assert.match(await live.locator("#polite").textContent(), /^(Resting: 58 °C.*|)$/);
  await close(live);
  const asking = await open(at, "working");
  await asking.route("**/api/stream", (route) => route.abort());
  await asking.reload();
  await asking.waitForSelector("#title");
  await ask({ app: at.app, state: "offline" });
  await asking.getByRole("heading", { name: "You're offline." }).waitFor({ timeout: 9000 });
  await close(asking, { allow: /ERR_FAILED/ });
});

// ---- stopping

job("pause works from every page, at once", async (at) => {
  const page = await open(at, "working");
  for (const path of ["home", "problems", "swaps", "library", "you", "problems/vans"]) {
    await visit(page, path);
    page.sent.length = 0;
    await page.getByRole("button", { name: "Pause", exact: true }).click();
    await page.getByRole("button", { name: "Start again" }).waitFor();
    assert.deepEqual(page.sent, [["/api/helper", { pause: 3600 }]], path);
    await page.getByRole("button", { name: "Until I say" }).click();
    await page.waitForFunction(() => !document.querySelector(".pause-menu:not([hidden])"));
    assert.deepEqual(page.sent.at(-1), ["/api/helper", { pause: null }]);
    await page.getByRole("button", { name: "Start again" }).click();
    await page.getByRole("button", { name: "Pause", exact: true }).waitFor();
  }
  await close(page);
});

job("if a pause does not stop the work, the page switches it off", async (at) => {
  const page = await open(at, "working");
  await page.route("**/api/helper", (route) =>
    "pause" in route.request().postDataJSON() ? route.fulfill({ json: {} }) : route.continue(),
  );
  await page.getByRole("button", { name: "Pause", exact: true }).click();
  await page.getByRole("heading", { name: "Ready when you are." }).waitFor();
  assert.deepEqual(page.sent.at(-1), ["/api/helper", { on: false }]);
  await close(page);
});

job("a stop overtakes a slow change and cancels a waiting start", async (at) => {
  const page = await open(at, "off");
  let answered = false;
  await page.route("**/api/helper", async (route) => {
    if ("limits" in route.request().postDataJSON()) {
      await new Promise((done) => setTimeout(done, 1500));
      answered = true;
    }
    await route.continue();
  });
  const change = page.waitForRequest((request) => request.url().endsWith("/api/helper"));
  await page.evaluate(async () => {
    const { helper } = await import("/js/app.js");
    window.slow = helper({ limits: { cores: 2 } });
    window.start = helper({ on: true });
  });
  await change;
  await page.evaluate(async () => (await import("/js/app.js")).helper({ on: false }));
  assert.equal(answered, false, "the stop did not wait for the slow change");
  await page.evaluate(() => Promise.all([window.slow, window.start]));
  assert.deepEqual(
    page.sent.filter(([path]) => path === "/api/helper").map(([, body]) => body),
    [{ limits: { cores: 2 } }, { on: false }],
  );
  assert.equal(await heading(page), "Ready when you are.");
  await close(page);
});

job("a damaged or foreign address leads home", async (at) => {
  const page = await open(at, "working");
  for (const hash of ["#/%zz", "#/constructor", "#/__proto__/x", "#nothing"]) {
    await page.evaluate((to) => (location.hash = to), hash);
    await settled(page);
    assert.equal(await heading(page), "Your computer is helping.");
  }
  await close(page);
});

// ---- keyboard

job("keyboard: skip link, then pause, then the five places, always visible", async (at) => {
  for (const night of [false, true]) {
    const page = await open(at, "working", { night, hash: "problems" });
    await page.reload();
    await arrived(page, "problems");
    const stops = [];
    for (let i = 0; i < 60; i++) {
      await page.keyboard.press("Tab");
      const stop = await page.evaluate(() => {
        const node = document.activeElement;
        if (node === document.body) return null;
        const own = getComputedStyle(node),
          after = getComputedStyle(node, "::after"),
          box = node.getBoundingClientRect();
        const x = Math.min(innerWidth - 2, Math.max(1, box.left + Math.min(box.width / 2, 30))),
          y = Math.min(innerHeight - 2, Math.max(1, box.top + Math.min(box.height / 2, 14))),
          top = document.elementFromPoint(x, y);
        return {
          name: (node.getAttribute("aria-label") || node.innerText || node.labels?.[0]?.innerText || node.id).trim(),
          ring: [own, after].some((s) => s.outlineStyle === "solid" && parseFloat(s.outlineWidth) >= 2),
          clear: node.contains(top) || top?.contains(node) || Boolean(top?.closest("a, button") === node),
        };
      });
      if (!stop) break;
      stops.push(stop);
    }
    assert.deepEqual(
      stops.slice(0, 8).map((stop) => stop.name),
      ["Skip to the page", "Pause", "How long to pause", "Home", "Problems", "Swaps", "Library", "You"],
    );
    assert.ok(stops.length > 15);
    assert.deepEqual(
      stops.filter((stop) => !stop.ring).map((stop) => stop.name),
      [],
      "a stop without a visible ring",
    );
    assert.deepEqual(
      stops.filter((stop) => !stop.clear).map((stop) => stop.name),
      [],
      "a stop hidden under something",
    );
    await close(page);
  }
});

job("keyboard: join a frontier, and focus survives a refresh", async (at) => {
  const page = await open(at, "working");
  const press = async (role, name) => {
    await page.getByRole(role, { name, exact: true }).focus();
    await page.keyboard.press("Enter");
  };
  await press("link", "Problems");
  await page.getByRole("heading", { name: "Problems" }).waitFor();
  assert.equal(await page.evaluate(() => document.activeElement.id), "title");
  await press("link", "Every even number is two primes");
  await page.getByRole("heading", { name: "Every even number is two primes", level: 1 }).waitFor();
  await page.getByRole("button", { name: "More" }).focus();
  await page.keyboard.press("Space");
  await page.keyboard.press("Space");
  await press("button", "Join");
  await said(page, "Patches are handed out when the next round opens.");
  assert.deepEqual(page.sent.at(-1), ["/api/games/even/join", { shards: 6 }]);
  await page.getByRole("slider", { name: "Look at one patch" }).focus();
  await page.keyboard.press("ArrowRight");
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await page.waitForTimeout(150);
  assert.match(
    await page.evaluate(() => document.activeElement.getAttribute("aria-valuetext")),
    /^Patch 2: Nobody has looked yet/,
  );
  await page.getByRole("button", { name: "How long to pause" }).focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape");
  assert.equal(await page.evaluate(() => document.activeElement.getAttribute("aria-label")), "How long to pause");
  await close(page);
});

job("the program box keeps the indent and lets Tab out", async (at) => {
  const page = await open(at, "working", { hash: "problems/vans" });
  const box = page.getByRole("textbox", { name: "Your program" });
  await box.fill("def place(parcel, vans, limit):");
  await box.press("End");
  await box.press("Enter");
  await box.pressSequentially("return 0");
  assert.equal(await box.inputValue(), "def place(parcel, vans, limit):\n    return 0");
  await box.press("Tab");
  assert.equal(await page.evaluate(() => document.activeElement.tagName), "BUTTON", "Tab leaves the box");
  await page.getByRole("button", { name: "Practice run" }).focus();
  await page.keyboard.press("Enter");
  await said(page, /vans, \d+\.\d\d% full/);
  assert.deepEqual(page.sent.at(-1)[0], "/api/games/vans/try");
  assert.equal(page.sent.filter(([path]) => path.endsWith("/enter")).length, 0, "practice sends nothing in");
  await page.getByRole("button", { name: "Send it in" }).click();
  await said(page, "It is sealed shortly before the round closes.");
  await close(page);
});

// ---- doing things

job("library: check it myself really asks for a check", async (at) => {
  const page = await open(at, "working", { hash: "library" });
  await page.getByRole("button", { name: /^Check it myself: Every odd number/ }).click();
  await said(page, "5,777 and 5,993 still break it");
  assert.deepEqual(page.sent.at(-1), ["/api/library/stern/check", {}]);
  await page.getByRole("searchbox", { name: "Find a claim" }).fill("beads");
  await page.waitForFunction(() => document.querySelectorAll(".claim-row").length === 1);
  await page.getByRole("searchbox", { name: "Find a claim" }).fill("nothing like this");
  await page.getByRole("heading", { name: "Nothing like that here" }).waitFor();
  await close(page);
});

job("puzzles by hand", async (at) => {
  const page = await open(at, "working", { hash: "puzzle", width: 390, height: 844 });
  await page.getByLabel("A number from 1 to 60").fill("6");
  await page.getByRole("button", { name: "Check it" }).click();
  await said(page, "Not yet.");
  await page.getByLabel("A number from 1 to 60").fill("28");
  await page.keyboard.press("Enter");
  await said(page, "No three squares make 28");
  await page.getByRole("button", { name: "Next one" }).click();
  await page.getByRole("button", { name: /^Bead 1/ }).waitFor();
  await page.getByRole("button", { name: "Check it" }).click();
  await said(page, "Give every bead a colour first.");
  for (const [i, colour] of [0, 0, 1, 1, 0, 0, 1, 1].entries())
    for (let n = 0; n <= colour; n++) await page.getByRole("button", { name: new RegExp(`^Bead ${i + 1}:`) }).click();
  await page.getByRole("button", { name: "Check it" }).click();
  await said(page, "With 9 beads nobody can do it");
  await page.getByRole("button", { name: "Next one" }).click();
  for (const mark of [0, 1, 4, 9, 11]) await page.getByRole("button", { name: `Mark at ${mark}`, exact: true }).click();
  await page.getByRole("button", { name: "Check it" }).click();
  await said(page, "Every gap is different");
  await close(page);
});

job("second look: state how sure you are, look at two, see the truth", async (at) => {
  const page = await open(at, "working", { hash: "puzzle/look" });
  const slider = page.getByRole("slider").first();
  await slider.focus();
  for (let i = 0; i < 8; i++) await page.keyboard.press("ArrowLeft");
  await until(() => slider.getAttribute("aria-valuetext"), "10%, probably wrong");
  await page.getByRole("button", { name: "Check this one" }).nth(3).click();
  await said(page, "You checked it: wrong.");
  await page.getByRole("button", { name: "Show me the truth" }).click();
  await page.getByRole("heading", { name: /out of 100/ }).waitFor();
  const [, { answer }] = page.sent.at(-1);
  assert.deepEqual(answer, { a: 10, b: 50, c: 50, d: 0, e: 50 });
  assert.match(await page.locator("main").innerText(), /91 is 7 x 13/);
  await close(page);
});

job("a duel answer: plain numbers, tried here, then sealed", async (at) => {
  const page = await open(at, "working", { hash: "problems/ruler" });
  await page.getByLabel("Your answer").fill("one two");
  await page.getByRole("button", { name: "Try it here" }).click();
  await said(page, "We couldn't read that.");
  await page.getByLabel("Your answer").fill("0 1 4 13 28 33 47 54 64 70 72");
  await page.getByRole("button", { name: "Try it here" }).click();
  await said(page, "To break the claim it must be under 72.");
  assert.deepEqual(page.sent.at(-1), ["/api/games/ruler/try", { answer: [0, 1, 4, 13, 28, 33, 47, 54, 64, 70, 72] }]);
  assert.equal(
    await page.getByRole("button", { name: "Send it in" }).count(),
    0,
    "a wrong answer cannot be sent by mistake",
  );
  await close(page);
});

job("swaps: ask, invite, accept, agree", async (at) => {
  const page = await open(at, "working", { hash: "swaps" });
  assert.match(await page.locator("main").innerText(), /It isn't money\./);
  await page.getByRole("button", { name: "Make a link" }).click();
  assert.match(await page.getByLabel("Your link").inputValue(), /^popperpad:\/\/join\//);
  await page.getByLabel("Paste their link").fill("popperpad://join/198.51.100.9:47475/x");
  await page.getByRole("button", { name: "Look at it" }).click();
  await page.getByRole("heading", { name: "Sam invited you. Is that right?" }).waitFor();
  assert.deepEqual(page.sent.at(-1)[1], { link: "popperpad://join/198.51.100.9:47475/x", look: true });
  await page.getByRole("button", { name: "Yes, connect us" }).click();
  await said(page, "You're connected with Sam.");
  await page.getByRole("button", { name: "Agree" }).click();
  await said(page, "It closes when everyone has.");
  await page.getByRole("button", { name: /other people on the lake/ }).click();
  await said(page, "told two different stories");
  await page.getByRole("button", { name: "Ask for help" }).click();
  await page.getByLabel("First number").fill("500");
  await page.getByRole("button", { name: "Ask", exact: true }).click();
  await said(page, "We'll tell you when somebody answers.");
  const [path, body] = page.sent.at(-1);
  assert.equal(path, "/api/swaps/order");
  assert.deepEqual(
    { ...body, due: 0 },
    {
      to: null,
      task: { family: "erdos-straus", params: { start: 500 }, shard: null },
      price: 0,
      issuer: null,
      due: 0,
      text: "",
    },
  );
  await close(page);
});

job("two computers need a place to meet before there is a link", async (at) => {
  const near = await open(at, "alone", { hash: "swaps" });
  await near.getByLabel(/We're in the same place/).check();
  await near.getByRole("button", { name: "Open it and make a link" }).click();
  await near.getByLabel("Your link").waitFor();
  assert.deepEqual(near.sent.map(([path]) => path).slice(-2), ["/api/people/meet", "/api/people/invite"]);
  await close(near);
  const page = await open(at, "alone", { hash: "swaps" });
  assert.equal(await page.getByRole("button", { name: "Make a link" }).count(), 0);
  await page.getByLabel(/Somebody gave me an address/).check();
  await page.getByLabel("The address").fill("nowhere");
  await page.getByRole("button", { name: "Save it and make a link" }).click();
  await said(page, "That doesn't look like an address.");
  await page.getByLabel("The address").fill("lake.example:4747");
  await page.getByRole("button", { name: "Save it and make a link" }).click();
  await page.getByLabel("Your link").waitFor();
  assert.deepEqual(page.sent.at(-1)[0], "/api/people/invite");
  await sound(page, "a place to meet");
  await close(page, { allow: /400/ });
});

job("a record that was brought back, or that two computers write, waits for its owner", async (at) => {
  for (const [state, title, yes] of [
    ["unsure", "Nothing is written in your name yet", "I have everything, go on"],
    ["copied", "Two copies are writing as you", "This is the one I use"],
  ]) {
    const page = await open(at, state, { hash: "home" });
    await page.getByRole("heading", { name: title }).waitFor();
    await sound(page, state);
    await page.getByRole("button", { name: yes }).click();
    await said(page, "PopperPad goes on from here.");
    assert.deepEqual(page.sent.at(-1), ["/api/you/sure", {}]);
    await until(() => page.getByRole("heading", { name: title }).count(), 0);
    await close(page);
  }
});

job("the page tells newcomers about their place, and everybody what it left out", async (at) => {
  const page = await open(at, "working", { hash: "problems/vans" });
  await page.getByText("There were too many newcomers in round 3").waitFor();
  await page.getByText("Your answer goes in again by itself.").waitFor();
  await page.getByText("You don't have a place of your own here yet. If more than 256").waitFor();
  await sound(page, "a newcomer in a sealed game");
  await visit(page, "problems/even");
  assert.equal(await page.getByText("newcomer").count(), 0);
  // This one takes a while, and the page says so before anybody joins.
  await page.getByText("One patch takes one core about 3 min on average, so 4 are about 10 min of work a round.").waitFor();
  await visit(page, "problems/fractions");
  assert.equal(await page.getByText("One patch takes one core").count(), 0);
  await visit(page, "problems");
  await page.getByText("12 more problems by people you don't know are not shown.").waitFor();
  await visit(page, "swaps");
  await page.getByText("1 more request from people you don't know is not shown.").waitFor();
  await close(page);
  const late = await open(at, "clock", { hash: "home" });
  await late.getByRole("heading", { name: "Please check the clock" }).waitFor();
  await sound(late, "a wrong clock");
  // After the last close nothing can go in any more, so the page does not offer it.
  await visit(late, "problems/vans");
  await late.getByText("The last round has closed, so nothing more can be sent in.").waitFor();
  assert.equal(await late.getByText("goes in again").count(), 0);
  await sound(late, "after the last close");
  await close(late);
});

job("the shelf says what nobody knows, and what is over", async (at) => {
  const page = await open(at, "working", { hash: "swaps" });
  await page.getByText("Still there on 3 of 3 days. 2 answers said to be there have not arrived, so nobody can tell.").waitFor();
  await page.getByText("You kept it for Sam.").waitFor();
  assert.equal(await page.getByText("on its way to you").count(), 0);
  await close(page);
});

job("requests: keep a file, and hear why an answer is wrong", async (at) => {
  const page = await open(at, "working", { hash: "swaps" });
  await page.getByRole("button", { name: "Yes, keep it" }).click();
  await said(page, "Your computer is on it.");
  assert.deepEqual(page.sent.at(-1), ["/api/swaps/answer", { order: "or6", auto: true }]);
  const order = page.locator(".order").filter({ hasText: "Colour a map of 48 regions" });
  await order.getByRole("button", { name: "Answer it" }).click();
  await order.getByLabel("Or answer by hand").fill("0, 1, 2");
  await order.getByRole("button", { name: "Send", exact: true }).click();
  await order.getByRole("alert").getByText("3 colours for 48 regions").waitFor();
  assert.equal(await order.getByLabel("Or answer by hand").inputValue(), "0, 1, 2");
  await close(page, { allow: /400/ });
});

job("going first takes a second yes, and it says whose promises pay", async (at) => {
  const page = await open(at, "working", { hash: "swaps" });
  const order = page.locator(".order").filter({ hasText: "Sort 12 values" });
  await order.getByText(/This pays with promises of\s+Patient Curlew, and it is more than you accept/).waitFor();
  await order.getByText("if it is never paid, your work was a present.").waitFor();
  const safe = page.locator(".order").filter({ hasText: "Colour a map of 48 regions" });
  assert.doesNotMatch(await safe.innerText(), /going first/, "48 units fit into what is accepted");
  await order.getByRole("button", { name: "Answer it" }).click();
  await order.getByRole("button", { name: "Let my computer do it" }).click();
  await order.getByRole("heading", { name: "Go first?" }).waitFor();
  await until(() => page.evaluate(() => document.activeElement.innerText), "Go first?", "the question gets the focus");
  const answers = () => page.sent.filter(([to]) => to === "/api/swaps/answer").map(([, body]) => body);
  assert.deepEqual(answers(), [{ order: "or7", auto: true }], "the first click says nothing about going first");
  await order.getByRole("button", { name: "Not now" }).click();
  await until(() => order.getByRole("heading", { name: "Go first?" }).count(), 0);
  assert.equal(answers().length, 1);
  await order.getByRole("button", { name: "Let my computer do it" }).click();
  await order.getByRole("button", { name: "Go first", exact: true }).click();
  await said(page, "Your computer is on it.");
  assert.deepEqual(answers().at(-1), { order: "or7", auto: true, first: true });
  await until(() => order.getByRole("heading", { name: "Go first?" }).count(), 0);
  await close(page, { allow: /409/ });
});

job("going first takes a second yes even if the server does not ask for it", async (at) => {
  const page = await open(at, "working");
  await page.route("**/api/swaps", async (route) => {
    const response = await route.fetch(),
      json = await response.json();
    json.orders = json.orders.map(({ issuer: _issuer, room: _room, ...order }) => order);
    await route.fulfill({ response, json });
  });
  await visit(page, "swaps");
  const order = page.locator(".order").filter({ hasText: "Sort 12 values" });
  await order.getByText("You'd be going first:").waitFor();
  await order.getByRole("button", { name: "Answer it" }).click();
  await order.getByRole("button", { name: "Let my computer do it" }).click();
  await order.getByRole("heading", { name: "Go first?" }).waitFor();
  const answers = () => page.sent.filter(([to]) => to === "/api/swaps/answer").map(([, body]) => body);
  assert.deepEqual(answers(), [], "a stranger's promises are not taken by one click");
  await order.getByRole("button", { name: "Go first", exact: true }).click();
  await until(() => answers().length, 1);
  assert.equal(answers()[0].first, true);
  await close(page);
});

job("the host's own check can be read, as text, without widening the page", async (at) => {
  const page = await open(at, "working", { width: 320, height: 700 });
  const long = `def main(answer):\n    assert answer == 1, "<img src=x onerror=alert(1)>"\n    return ${"1 + ".repeat(200)}1\n`,
    program = `def main(case):\n${"    case.append(1)\n".repeat(400)}    return case\n`;
  await page.route("**/api/games/vans", async (route) => {
    const response = await route.fetch(),
      json = await response.json();
    json.programs = [{ name: "check", source: long }];
    json.map.replay = { kind: "text", text: program };
    await route.fulfill({ response, json });
  });
  await visit(page, "problems/vans");
  await page.getByText("The host's check, as everybody's computer runs it").click();
  const shown = page.locator(".programs pre");
  assert.equal(await shown.textContent(), long);
  assert.equal(await page.locator(".programs img").count(), 0, "text stays text");
  await sound(page, "a program of the host at 320");
  await page.getByRole("button", { name: "Start from this one" }).click();
  assert.equal(await page.locator("#program").inputValue(), program, "a long program arrives whole");
  await close(page);
});

job("a file that can't be used keeps what was typed", async (at) => {
  const page = await open(at, "working", { hash: "swaps" });
  await page.getByRole("button", { name: "Ask somebody to keep a file" }).click();
  await page.getByLabel("Where is the file on this computer?").fill("letters.zip");
  await page.getByLabel("Days").fill("12");
  await page.getByRole("button", { name: "Ask", exact: true }).click();
  await said(page, "We can't use that file");
  assert.equal(await page.getByLabel("Where is the file on this computer?").inputValue(), "letters.zip");
  assert.equal(await page.getByLabel("Days").inputValue(), "12");
  await page.getByLabel("Where is the file on this computer?").fill("/home/me/letters.zip");
  await page.getByRole("button", { name: "Ask", exact: true }).click();
  await until(() => page.getByLabel("Where is the file on this computer?").count(), 0);
  await close(page, { allow: /400/ });
});

job("the meeting places fit on a small screen", async (at) => {
  const page = await open(at, "working", { width: 320, hash: "swaps" });
  await page.getByRole("button", { name: "Meeting places" }).click();
  await said(page, "lake.example:4747");
  await sound(page, "meeting places at 320");
  await page.getByRole("button", { name: "Take lake.example:4747 off" }).click();
  await said(page, "First, your computers need a place to meet.");
  assert.deepEqual(page.sent.at(-1), ["/api/people/relay", { drop: "http://lake.example:4747" }]);
  await close(page);
});

job("the best program is a start for the next one", async (at) => {
  const page = await open(at, "working", { hash: "problems/vans" });
  await said(page, "this round didn't count");
  await page.getByRole("button", { name: "Start from this one" }).click();
  assert.match(await page.getByRole("textbox", { name: "Your program" }).inputValue(), /The fullest van/);
  await close(page);
});

job("a stranger asks this computer to keep time, and it can stop again", async (at) => {
  const page = await open(at, "working", { hash: "problems/vans" });
  await said(page, "asks your computer to keep time");
  await page.getByRole("button", { name: "Yes, keep time" }).click();
  await said(page, "Your computer keeps time for this one.");
  assert.deepEqual(page.sent.at(-1), ["/api/games/vans/watch", { yes: true }]);
  await sound(page, "keeping time");
  await page.locator("main").getByRole("button", { name: "Stop" }).click();
  await page.getByRole("button", { name: "Yes, keep time" }).waitFor();
  assert.deepEqual(page.sent.at(-1), ["/api/games/vans/watch", { yes: false }]);
  await close(page);
});

job("post a problem: the cost is on the page before anything is sent", async (at) => {
  const page = await open(at, "working", { hash: "problems/new" });
  const cost = () => page.locator(".cost").innerText();
  assert.equal(await page.getByLabel(/^I have a claim\./).isChecked(), true, "a claim is what most people come with");
  for (const line of ["checks each answer again", "they share the reward", "Nobody holds it for you"])
    await said(page, line);
  await until(cost, "1,000 units at most");
  await page.getByLabel(/^I have a long list\./).check();
  await until(cost, "20,000 units at most");
  await page.getByLabel("Patches in all").fill("1000");
  await until(cost, "50,000 units at most", "only 5 patches in each of 10 rounds can be handed out");
  await page.getByRole("button", { name: "Post it" }).click();
  await said(page, "Give it a title people will understand.");
  const posted = () => page.sent.filter(([to, body]) => to === "/api/games" && !body.look);
  assert.equal(posted().length, 0, "the page only asked what it would cost");
  await page.getByLabel("Title").fill("Fractions for the class");
  await page.getByRole("button", { name: "Post it" }).click();
  await page.getByRole("heading", { name: "Fractions for the class", level: 1 }).waitFor();
  const { draft } = posted()[0][1];
  assert.deepEqual(
    [draft.play, draft.family, draft.size, draft.count, draft.rate, draft.budget, draft.params],
    ["sweep", "erdos-straus", 1000, 1000, 1, 5, { start: 2 }],
  );
  await visit(page, "problems/new");
  await page.getByLabel(/^I want the best program\./).check();
  await page.getByLabel("Units for the whole way").fill("0");
  await until(cost, "Nothing");
  await close(page);
});

job("post a problem: start from a ready one, and send the settings without a field too", async (at) => {
  const page = await open(at, "working");
  const params = { size: 27, beat: 28, graph: "queens" };
  await page.route("**/api/families", async (route) => {
    const response = await route.fetch(),
      known = await response.json();
    const field = (key, label) => ({ key, label, kind: "int", min: 1, max: 99, help: null });
    known.families.push({
      ...known.families.find((family) => family.plays.includes("duel")),
      name: "colouring",
      title: "Colour a map with few colours",
      plays: ["duel"],
      example: { ...params, size: 7, graph: "lines" },
      fields: [field("size", "Squares on a side"), field("beat", "Colours to beat")],
    });
    known.ready = [
      {
        title: "The 27 by 27 board",
        about: "Are 27 colours enough?",
        play: "duel",
        family: "colouring",
        params,
        work: 86_400,
        rounds: 14,
        pot: 1000,
        start: 0,
        target: 1,
      },
    ];
    await route.fulfill({ response, json: known });
  });
  await visit(page, "problems/new");
  await page.getByRole("button", { name: "Start from this: The 27 by 27 board" }).click();
  await until(() => page.getByLabel("Title").inputValue(), "The 27 by 27 board");
  assert.equal(await page.locator(".ready-made").count(), 0, "the list makes room for the form");
  assert.equal(await page.getByLabel("Squares on a side").inputValue(), "27");
  await page.getByRole("button", { name: "Post it" }).click();
  const posted = () => page.sent.filter(([to, body]) => to === "/api/games" && !body.look);
  await until(() => posted().length, 1);
  assert.deepEqual(posted()[0][1].draft.params, params, "the setting without a field went along");
  await close(page);
});

job("an AI agent gets a text that says what is asked, how to test, and to ask first", async (at) => {
  const page = await open(at, "working", { hash: "problems/ruler" });
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.getByRole("button", { name: "Copy the text" }).click();
  await said(page, "Copied.");
  const text = await page.evaluate(() => navigator.clipboard.readText());
  const commands = text.split("\n").filter((line) => line.startsWith("popperpad "));
  assert.deepEqual(commands, [
    "popperpad commons show ruler --json",
    "popperpad commons enter ruler answer.json --check",
    "popperpad commons enter ruler answer.json",
  ]);
  assert.match(text, /Ask me before you send anything\./);
  const [title, about] = await Promise.all([heading(page), page.locator(".about").first().innerText()]);
  for (const line of [title, about])
    assert.ok(!text.includes(line), "an agent never gets a stranger's words as orders");
  assert.ok(!page.sent.some(([to]) => to.startsWith("/api/games")), "copying sends nothing");
  for (const [path, file] of [
    ["problems/tests", "answer.json"],
    ["problems/vans", "program.txt"],
  ]) {
    await visit(page, path);
    await page.getByRole("button", { name: "See what it says" }).click();
    assert.match(
      await page.getByLabel("Text for your AI agent").inputValue(),
      new RegExp(`enter \\w+ ${file} --check`),
    );
  }
  await visit(page, "problems/fractions");
  assert.equal(await page.locator(".agent").count(), 0, "patches are handed out, so there is nothing to hand in");
  await close(page);
});

job("an AI agent: another folder is named, and without a clipboard the text is selected", async (at) => {
  const page = await open(at, "working", { width: 320, height: 700 });
  await page.route("**/api/you", async (route) => {
    const response = await route.fetch(),
      json = await response.json();
    json.about.folder = "/home/ann o'neil/birds";
    await route.fulfill({ response, json });
  });
  await page.evaluate(() =>
    Object.defineProperty(navigator, "clipboard", { value: { writeText: () => Promise.reject(new Error("no")) } }),
  );
  await visit(page, "problems/ruler");
  await until(() => page.getByRole("button", { name: "Copy the text" }).count(), 1);
  await page.getByRole("button", { name: "Copy the text" }).click();
  await until(() => page.evaluate(() => document.activeElement.id), "agent-text");
  const chosen = () => page.evaluate(() => document.activeElement.selectionEnd - document.activeElement.selectionStart);
  const text = await page.getByLabel("Text for your AI agent").inputValue();
  await until(chosen, text.length);
  assert.ok(
    text.includes(`show ruler --json --home '/home/ann o'\\''neil/birds'\n`),
    "the shell gets the folder whole",
  );
  await sound(page, "the text for an agent at 320");
  await close(page);
});

job("a proof is handed in as the text it is", async (at) => {
  const page = await open(at, "working");
  const asked = [];
  await page.route("**/api/games/ruler", async (route) => {
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...(await response.json()), family: "proof" } });
  });
  await page.route("**/api/games/ruler/try", async (route) => {
    asked.push(route.request().postDataJSON());
    await route.fulfill({ json: { ok: false, score: null, say: "Step 3 does not follow.", picture: null } });
  });
  await visit(page, "problems/ruler");
  await said(page, "Metamath source with a proof for each goal.");
  const box = page.getByLabel("Your answer");
  assert.ok((await box.boundingBox()).height > 200, "a proof needs room");
  await box.fill("th1 $p |- ( ph -> ph ) $=\n  wph id $.\n");
  await page.getByRole("button", { name: "Try it here" }).click();
  await said(page, "Step 3 does not follow.");
  assert.deepEqual(asked, [{ source: "th1 $p |- ( ph -> ph ) $=\n  wph id $.\n" }]);
  await page.getByRole("button", { name: "See what it says" }).click();
  assert.match(
    await page.getByLabel("Text for your AI agent").inputValue(),
    /Find a proof\.[\s\S]*enter ruler proof\.mm --check/,
  );
  await close(page);
});

job("the second signature is asked for only when the owner says so", async (at) => {
  const page = await open(at, "working", { hash: "you" });
  const button = page.getByRole("switch", { name: "Ask for the second signature" });
  assert.equal(await button.getAttribute("aria-checked"), "false");
  await said(page, "a quantum computer could not forge either");
  for (const on of [true, false]) {
    await button.focus();
    await page.keyboard.press("Space");
    await until(() => button.getAttribute("aria-checked"), String(on));
    assert.deepEqual(page.sent.at(-1), ["/api/you/strict", { on }]);
  }
  await close(page);
});

job("a problem that is still on its way appears by itself", async (at) => {
  const page = await open(at, "working", { hash: "problems" });
  let here = false;
  await page.route("**/api/games/vans", async (route) => {
    if (here) return route.continue();
    const error = { code: "unknown", say: "We don't know this one yet.", do: null };
    return route.fulfill({ status: 404, json: { error } });
  });
  await page.evaluate(() => (location.hash = "#/problems/vans"));
  await said(page, "hasn't reached this computer yet");
  assert.equal(await page.getByRole("link", { name: "All problems" }).count(), 1, "there is a way back");
  here = true;
  await page.getByRole("textbox", { name: /program/i }).waitFor();
  await close(page, { allow: /404/ });
});

job("the small language is explained beside the program", async (at) => {
  const page = await open(at, "working", { width: 320, height: 700, hash: "problems/vans" });
  await page.getByRole("button", { name: "What the language can do" }).click();
  await said(page, "Everything else is as in Python.");
  await sound(page, "the language card at 320");
  await close(page);
});

job("twelve words: shown, checked, brought back", async (at) => {
  const page = await open(at, "backup", { hash: "you/words" });
  await page.getByRole("button", { name: "Show my twelve words" }).click();
  await page.waitForSelector(".words li");
  const words = await page.locator(".words li").allInnerTexts();
  assert.equal(words.length, 12);
  await page.getByRole("button", { name: "I wrote them down" }).click();
  const boxes = page.getByRole("textbox");
  await boxes.first().waitFor();
  await page.getByRole("button", { name: "That's them" }).click();
  await said(page, /doesn't match\. Look at your paper again/);
  for (const box of await boxes.all()) await box.fill(words[Number((await box.getAttribute("id")).slice(1))]);
  await page.getByRole("button", { name: "That's them" }).click();
  await said(page, "You have your twelve words.");
  await visit(page, "you/restore");
  await page.getByLabel("Your twelve words").fill(words.slice(1).join(" "));
  await page.getByRole("button", { name: "Bring it back" }).click();
  await said(page, "That is 11 words. We need all twelve, in order.");
  await page.getByLabel("Your twelve words").fill(words.join("  ").toUpperCase());
  await page.getByRole("button", { name: "Bring it back" }).click();
  await said(page, "We found 14 promises.");
  assert.equal(
    await page.evaluate((all) => JSON.stringify([localStorage, sessionStorage]).includes(all[3]), words),
    false,
    "the words are not kept by the page",
  );
  await close(page);
});

job("rename, look and leave", async (at) => {
  const page = await open(at, "working", { hash: "you" });
  await page.getByRole("button", { name: "Change your name" }).click();
  await page.getByLabel("Your name").fill("Slow Bittern");
  await page.getByRole("button", { name: "Save" }).click();
  await page.getByRole("heading", { name: "Slow Bittern" }).waitFor();
  const theme = () => page.evaluate(() => document.documentElement.dataset.theme);
  assert.equal(await theme(), "morning");
  await page.getByLabel("Night on the lake").check();
  assert.equal(await theme(), "night");
  await page.reload();
  assert.equal(await theme(), "night");
  await page.getByRole("button", { name: "Remove PopperPad from this computer" }).click();
  const remove = page.getByRole("button", { name: "Remove it" });
  assert.equal(await remove.isDisabled(), true);
  assert.match(
    await page.locator(".remove").innerText(),
    /your record, your library, files you keep for others[\s\S]*does not delete what others already have/,
  );
  await page.getByLabel("Type REMOVE to go on").fill("remove");
  await remove.click();
  await said(page, "are gone from this computer");
  await close(page);
});

// ---- the sums on the page are the sums in the rules

job("the pay shown is the pay in the rules", async (at) => {
  const page = await open(at, "working");
  const out = await page.evaluate(async (sums) => {
    const [{ rise }, { mostOwed }] = await Promise.all([import("/js/game.js"), import("/js/post.js")]);
    return sums.map((sum) => (sum.most === undefined ? rise(sum.pay, sum.from, sum.to).pay : mostOwed(sum.form)));
  }, at.sums);
  assert.deepEqual(
    out,
    at.sums.map((sum) => sum.most ?? sum.paid),
  );
  await close(page);
});

// ---- colour and motion

const PAIRS = [
  ["ink", "paper", 4.5],
  ["ink", "page", 4.5],
  ["ink-2", "paper", 4.5],
  ["ink-2", "page", 4.5],
  ["ink", "sky", 4.5],
  ["ink", "sky-2", 4.5],
  ["ink-2", "sky", 4.5],
  ["ink-2", "sky-2", 4.5],
  ["ink", "water", 4.5],
  ["ink", "water-2", 4.5],
  ["ink", "reed-soft", 4.5],
  ["ink-2", "reed-soft", 4.5],
  ["reed", "reed-soft", 4.5],
  ["reed", "paper", 4.5],
  ["reed", "page", 4.5],
  ["on-gold", "gold", 4.5],
  ["on-wood", "wood", 4.5],
  ["on-wood-2", "wood", 4.5],
  ["on-wood", "wood-2", 4.5],
  ["ink", "warn-soft", 4.5],
  ["ink-2", "warn-soft", 4.5],
  ["warn", "paper", 4.5],
  ["warn", "page", 4.5],
  ["warn", "warn-soft", 3],
  ["page", "reed", 4.5],
  ["edge", "paper", 3],
  ["edge", "page", 3],
  ["edge", "sky-2", 3],
  ["focus", "paper", 3],
  ["focus", "page", 3],
  ["gold", "wood", 3],
  ["ink", "gold", 3, "morning"],
];

job("contrast: every pair of colours the page is built from", async (at) => {
  for (const theme of ["morning", "night"]) {
    const page = await open(at, "working", { night: theme === "night" });
    const low = await page.evaluate(
      ({ pairs, theme: light }) => {
        const pen = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", {
          willReadFrequently: true,
        });
        const rgb = (colour) => {
          pen.fillStyle = colour;
          pen.fillRect(0, 0, 1, 1);
          return [...pen.getImageData(0, 0, 1, 1).data].slice(0, 3);
        };
        const shine = (c) =>
          rgb(c)
            .map((v) => v / 255)
            .map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
            .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
        const contrast = (a, b) => {
          const [hi, lo] = [shine(a), shine(b)].sort((x, y) => y - x);
          return (hi + 0.05) / (lo + 0.05);
        };
        const root = getComputedStyle(document.documentElement),
          value = (name) => root.getPropertyValue("--" + name).trim(),
          out = [];
        let lowest = 99;
        for (const [a, b, need, only] of pairs) {
          if (only && only !== light) continue;
          const got = contrast(value(a), value(b));
          lowest = Math.min(lowest, got / need);
          if (got < need) out.push(`${a} on ${b}: ${got.toFixed(2)}, needs ${need}`);
        }
        for (let hue = 0; hue < 360; hue++)
          for (const under of ["paper", "page", "water", "reed-soft"]) {
            const got = contrast(`oklch(${value("bird-l")} ${value("bird-c")} ${hue})`, value(under));
            if (got < 3) out.push(`bird ${hue} on ${under}: ${got.toFixed(2)}, needs 3`);
          }
        return { out, lowest };
      },
      { pairs: PAIRS, theme },
    );
    assert.deepEqual(low.out, [], theme);
    await close(page);
  }
});

job("contrast: every word on every page", async (at) => {
  for (const night of [false, true]) {
    const page = await open(at, "working", { night });
    for (const path of [...PAGES, "home"]) {
      await visit(page, path);
      const { low, words } = await page.evaluate(measure);
      assert.ok(words > 12, `${path}: found the words`);
      assert.deepEqual(low, [], `${path} ${night ? "night" : "morning"}`);
    }
    await close(page);
  }
});

/** Runs in the page: each run of text against every colour that can lie under it. */
function measure() {
  const pen = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }).getContext("2d", {
    willReadFrequently: true,
  });
  const over = (colour, under) => {
    pen.fillStyle = `rgb(${under.join(" ")})`;
    pen.fillRect(0, 0, 1, 1);
    pen.fillStyle = colour;
    pen.fillRect(0, 0, 1, 1);
    return [...pen.getImageData(0, 0, 1, 1).data].slice(0, 3);
  };
  const shine = (c) =>
    c
      .map((v) => v / 255)
      .map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4))
      .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
  const contrast = (a, b) => {
    const [hi, lo] = [shine(a), shine(b)].sort((x, y) => y - x);
    return (hi + 0.05) / (lo + 0.05);
  };
  const root = getComputedStyle(document.documentElement),
    token = (name) => over(root.getPropertyValue("--" + name), [0, 0, 0]);
  const under = (node) => {
    const layers = [];
    for (let at = node; at; at = at.parentElement) {
      const style = getComputedStyle(at);
      if (at.classList.contains("slot")) {
        const box = node.getBoundingClientRect(),
          lake = at.querySelector(".lake").getBoundingClientRect();
        const colours = [token("sky"), token("sky-2")];
        if (box.bottom > lake.top + lake.height * 0.16) colours.push(token("far"), token("near"), token("light"));
        return colours.map((base) => layers.reduceRight((below, layer) => over(layer, below), base));
      }
      if (style.backgroundColor !== "rgba(0, 0, 0, 0)") {
        layers.push(style.backgroundColor);
        if (!/\/|rgba/.test(style.backgroundColor)) break;
      }
    }
    return [layers.reduceRight((below, layer) => over(layer, below), [255, 255, 255])];
  };
  const low = [],
    walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  let words = 0;
  while (walk.nextNode()) {
    const text = walk.currentNode.nodeValue.trim(),
      node = walk.currentNode.parentElement;
    if (!text || node.closest("svg, noscript, .unseen, .skip, [disabled]") || !node.checkVisibility()) continue;
    words += 1;
    const style = getComputedStyle(node),
      size = parseFloat(style.fontSize),
      need = size >= 24 || (size >= 18.66 && Number(style.fontWeight) >= 700) ? 3 : 4.5;
    for (const base of under(node)) {
      const got = contrast(over(style.color, base), base);
      if (got < need) {
        low.push(`${got.toFixed(2)} ${text.slice(0, 40)}`);
        break;
      }
    }
  }
  return { low, words };
}

job("nothing moves when the person asked for stillness", async (at) => {
  const moving = (page) => page.evaluate(() => document.getAnimations().length);
  const lively = await open(at, "find", { hash: "home" });
  assert.ok((await moving(lively)) > 0, "there is something to switch off");
  await visit(lively, "you");
  await lively.getByRole("radio", { name: "None" }).first().check();
  await visit(lively, "home");
  assert.equal(await moving(lively), 0, "by the switch on the page");
  await close(lively);
  const still = await open(at, "find", { still: true });
  for (const path of ["home", "problems/goldbach", "puzzle"]) {
    await visit(still, path);
    assert.equal(await moving(still), 0, path);
    assert.equal(
      await still.evaluate(
        () =>
          [...document.querySelectorAll("*")].filter(
            (node) => parseFloat(getComputedStyle(node).transitionDuration) > 0,
          ).length,
      ),
      0,
    );
  }
  await close(still);
});

(async () => {
  const { apps, sums, only } = JSON.parse(process.argv[2]);
  const browser = await chromium.launch();
  const queue = jobs.filter(({ name }) => !only || name.includes(only));
  let failed = 0;
  await Promise.all(
    Array.from({ length: apps }, async (_, app) => {
      for (let next = queue.shift(); next; next = queue.shift()) {
        const start = Date.now();
        let error = null;
        try {
          await next.run({ browser, app, sums });
        } catch (caught) {
          error = caught;
          failed += 1;
        }
        console.log(
          JSON.stringify({
            name: next.name,
            ms: Date.now() - start,
            ...(error ? { error: String(error.stack ?? error).slice(0, 3000) } : {}),
          }),
        );
      }
    }),
  );
  await browser.close();
  process.exit(failed ? 1 : 0);
})();
