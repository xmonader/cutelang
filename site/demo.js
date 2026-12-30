// The front page's counter: a copy in HTML of the window that the program
// beside it opens. A click marks the lines of the program that run, in order.
// Without this script the page shows a picture of the window instead.
(() => {
  const demo = document.querySelector(".demo");
  const code = demo && demo.querySelector("pre code");
  const holder = demo && demo.querySelector(".stage");
  if (!code || !holder) return;

  demo.classList.add("live");
  code.innerHTML = code.innerHTML
    .split("\n")
    .map((line) => `<span class="line">${line || " "}</span>`)
    .join("");
  const lines = [...code.children];
  const find = (text) => lines.find((line) => line.textContent.trim().startsWith(text));
  const places = {
    handler: find("on clicked"),
    count: find("prop count"),
    label: find("QLabel"),
    enabled: find("enabled:"),
  };
  if (Object.values(places).some((line) => !line)) return;

  const notes = {};
  for (const key of ["count", "label", "enabled"]) {
    notes[key] = document.createElement("span");
    notes[key].className = "now";
    notes[key].setAttribute("aria-hidden", "true");
    places[key].append(notes[key]);
  }

  holder.innerHTML = `
    <div class="window" role="group" aria-label="The counter window, in HTML">
      <div class="titlebar">counter</div>
      <div class="client">
        <output class="count"></output>
        <button type="button" class="increment">Increment</button>
      </div>
    </div>
    <p class="hint"><span></span> <button type="button" class="again" hidden>Start again</button></p>`;
  const output = holder.querySelector("output");
  const button = holder.querySelector(".increment");
  const hint = holder.querySelector(".hint span");
  const again = holder.querySelector(".again");

  let count = 0;
  let timers = [];

  const show = () => {
    output.textContent = `Count: ${count}`;
    button.disabled = count >= 3;
    notes.count.textContent = `${count}`;
    notes.label.textContent = `"Count: ${count}"`;
    notes.enabled.textContent = `${count < 3}`;
  };
  const clear = () => {
    timers.forEach(clearTimeout);
    timers = [];
    lines.forEach((line) => line.classList.remove("ran"));
  };
  const at = (ms, run) => timers.push(setTimeout(run, ms));
  const mark = (...keys) => keys.forEach((key) => places[key].classList.add("ran"));

  button.addEventListener("click", () => {
    clear();
    count += 1;
    show();
    mark("handler");
    at(180, () => mark("count"));
    at(360, () => mark("label", "enabled"));
    at(2200, clear);
    if (count < 3) {
      hint.textContent = "The marked lines ran. The label and the button follow count by themselves.";
    } else {
      hint.textContent = "The button is off, because enabled reads count too.";
      again.hidden = false;
      again.focus({ preventScroll: true });
    }
  });
  again.addEventListener("click", () => {
    clear();
    count = 0;
    show();
    again.hidden = true;
    hint.textContent = "Click Increment and watch the code.";
    button.focus({ preventScroll: true });
  });
  hint.textContent = "Click Increment and watch the code.";
  show();
})();
