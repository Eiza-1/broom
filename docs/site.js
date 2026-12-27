{
  const $ = (q) => document.querySelector(q), all = (q) => [...document.querySelectorAll(q)];
  const names = { windows: "Windows", mac: "Mac", linux: "Linux" };
  const needs = { windows: "Windows 10 and 11, 64-bit.", mac: "Apple silicon and Intel.", linux: "64-bit Intel or AMD." };
  const endings = { windows: "setup.exe", mac: "macos.zip", linux: "linux-x64.tar.gz" };
  const os = platformOf(navigator), main = $("#main-download"), note = $("#main-note");

  if (names[os]) {
    main.textContent = `Download for ${names[os]}`;
    main.href = $(`.others [data-os=${os}]`).href;
    main.dataset.os = os;
    note.textContent = `Free. ${needs[os]}`;
    $(`article[data-os=${os}]`).classList.add("yours");
    $(`.others [data-os=${os}]`).remove();
    $(".others").prepend("Also for");
  } else if (os === "phone") {
    note.textContent = "Broom runs on computers, not phones. Send yourself the link and open it there.";
    main.textContent = "Send me the link";
    main.setAttribute("role", "button");
    main.addEventListener("click", async (e) => {
      e.preventDefault();
      const url = location.origin + location.pathname;
      try {
        if (navigator.share) await navigator.share({ title: "Broom", url });
        else { await navigator.clipboard.writeText(url); note.textContent = "Link copied. Open it on your computer."; }
      } catch (err) {
        if (err.name !== "AbortError") note.textContent = `Open ${url} on your computer.`;
      }
    });
  } else {
    main.href = "#install";
    main.textContent = "Choose your download";
  }

  // The links in the page already work. This only moves them to the newest version.
  fetch("https://api.github.com/repos/Eiza-1/broom/releases/latest").then((r) => r.ok ? r.json() : null).then((release) => {
    if (!release) return;
    for (const [key, end] of Object.entries(endings)) {
      const file = release.assets.find((a) => a.name.endsWith(end));
      if (!file || !file.browser_download_url.startsWith("https://github.com/Eiza-1/broom/")) continue;
      all(`a[data-os=${key}]`).forEach((a) => { a.href = file.browser_download_url; });
      if (key === os) note.textContent = `Free. ${needs[os]} Version ${release.tag_name.replace("v", "")}, ${(file.size / 1e6).toFixed(1)} MB.`;
    }
  }).catch(() => {});

  const broom = $("#broom"), eyes = $("#eyes"), told = $("#told"), again = $("#again"), piles = all(".pile");
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const wait = (ms) => new Promise((done) => setTimeout(done, still ? 0 : ms));
  let busy = false, swept = 0;

  addEventListener("pointermove", (e) => {
    const r = broom.getBoundingClientRect(), x = e.clientX - r.x - r.width / 2, y = e.clientY - r.y - r.height / 4;
    const far = Math.hypot(x, y) || 1, pull = Math.min(far / 300, 1);
    eyes.setAttribute("transform", `translate(${x / far * pull * 19} ${y / far * pull * 17})`);
  }, { passive: true });

  piles.forEach((pile) => pile.addEventListener("click", async () => {
    if (busy || pile.classList.contains("gone")) return;
    busy = true;
    broom.classList.remove("pleased");
    broom.classList.add("sweeping");
    const from = broom.parentElement.getBoundingClientRect(), to = pile.getBoundingClientRect();
    const start = parseFloat(getComputedStyle(broom.parentElement).paddingLeft);
    broom.style.transform = `translateX(${to.x + to.width / 2 - from.x - start - broom.clientWidth / 2}px)`;
    await wait(850);
    pile.classList.add("gone");
    await wait(700);
    pile.querySelector("b").textContent = "Clean";
    pile.setAttribute("aria-disabled", "true");
    swept += parseFloat(pile.dataset.gb);
    broom.style.transform = "";
    broom.classList.remove("sweeping");
    const left = piles.some((p) => !p.classList.contains("gone") && p.offsetParent);
    told.textContent = left ? `Swept ${swept.toFixed(1)} GB. The real one asks you first.` : `All clean: ${swept.toFixed(1)} GB back. The real one asks you first.`;
    again.hidden = false;
    broom.classList.add("pleased");
    busy = false;
  }));

  again.addEventListener("click", () => {
    if (busy) return;
    swept = 0;
    again.hidden = true;
    broom.classList.remove("pleased");
    piles.forEach((p) => { p.classList.remove("gone"); p.removeAttribute("aria-disabled"); p.querySelector("b").textContent = `${p.dataset.gb} GB`; });
    told.textContent = "Click a pile to sweep it.";
  });
}
