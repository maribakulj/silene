// The pages work without this script. It makes them smoother: a file can be
// dropped, its progress is shown, and a page that waits follows by itself.
"use strict";

for (const form of document.querySelectorAll("form")) {
  form.addEventListener("submit", (event) => {
    const button = event.submitter || form.querySelector("button");
    if (form.dataset.upload !== undefined && form.querySelector("[type=file]").files.length) {
      event.preventDefault();
      send(form, button);
    }
    // After the browser has read the form: a disabled button is not sent.
    setTimeout(() => busy(button), 0);
  });
}

function busy(button) {
  if (!button || !button.dataset.busy) return;
  button.disabled = true;
  button.textContent = button.dataset.busy;
}

// Coming back to a page the browser kept: its buttons work again.
addEventListener("pageshow", (event) => {
  if (event.persisted) location.reload();
});

function send(form, button) {
  const bar = document.createElement("progress");
  bar.max = 1;
  bar.setAttribute("aria-label", button.dataset.busy || button.textContent);
  form.append(bar);
  const request = new XMLHttpRequest();
  request.upload.onprogress = (event) => {
    if (event.lengthComputable && event.loaded < event.total) bar.value = event.loaded / event.total;
    else bar.removeAttribute("value");
  };
  request.onload = () => {
    // Sent on to another page, or answered in place.
    if (request.status < 400 && request.responseURL !== form.action) location.assign(request.responseURL);
    else show(request.responseText);
  };
  // The page of the server says why, or the browser does.
  request.onerror = () => form.submit();
  request.open("POST", form.action);
  request.send(new FormData(form));
}

function show(text) {
  const page = new DOMParser().parseFromString(text, "text/html");
  document.querySelector("main").replaceWith(page.querySelector("main"));
  document.title = page.title;
}

for (const zone of document.querySelectorAll("[data-drop]")) {
  const input = zone.querySelector("[type=file]");
  const over = (on) => (event) => {
    event.preventDefault();
    zone.classList.toggle("over", on);
  };
  zone.querySelector(".dropping").hidden = false;
  zone.addEventListener("dragover", over(true));
  zone.addEventListener("dragleave", over(false));
  zone.addEventListener("drop", (event) => {
    over(false)(event);
    if (!event.dataTransfer.files.length) return;
    input.files = event.dataTransfer.files;
    zone.closest("form").requestSubmit();
  });
}

async function follow(zone) {
  try {
    const answer = await fetch(location.href);
    if (answer.redirected) return location.replace(answer.url);
    const text = await answer.text();
    const page = new DOMParser().parseFromString(text, "text/html");
    const next = page.querySelector("[data-refresh]");
    if (!next) return location.reload();
    if (next.innerHTML !== zone.innerHTML && !zone.contains(document.activeElement)) {
      zone.innerHTML = next.innerHTML;
    }
  } catch {
    // Silene may be restarting: the next look will tell.
  }
  setTimeout(follow, 1000, zone);
}
const zone = document.querySelector("[data-refresh]");
if (zone) setTimeout(follow, 1000, zone);

for (const line of document.querySelectorAll("[data-copy]")) {
  if (!navigator.clipboard) break;
  const button = document.createElement("button");
  button.type = "button";
  button.className = "plain";
  button.textContent = line.dataset.copy;
  button.addEventListener("click", async () => {
    await navigator.clipboard.writeText(line.firstElementChild.textContent);
    button.textContent = line.dataset.copied;
  });
  line.append(button);
}
