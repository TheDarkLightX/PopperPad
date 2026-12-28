// Runs before the first paint, so that night never flashes white.
(() => {
  const root = document.documentElement;
  const read = (key) => {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  };
  const dark = matchMedia("(prefers-color-scheme: dark)");
  const apply = () => {
    const wish = read("pp.theme");
    root.dataset.theme = wish === "morning" || wish === "night" ? wish : dark.matches ? "night" : "morning";
    root.dataset.motion = read("pp.motion") === "still" ? "still" : "moving";
  };
  apply();
  dark.addEventListener("change", apply);
  addEventListener("pp-look", apply);
})();
