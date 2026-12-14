/* ==========================================================================
   Cosmic Conflict – Website-Skript
   1. Bild-Slots laden (data-bg)
   2. Hinweis, wenn die 3D-Ansicht nicht starten kann
   3. Aktuelles Jahr im Footer
   4. Bildansicht (Lightbox) für Galerien
   Die 3D-Modelle selbst: js/showroom.js
   ========================================================================== */
(() => {
  "use strict";

  /* 1. Bild-Slots
     <div class="bg-slot" data-bg="img/start/hero.jpg"></div>
     Klappt das Laden, wird das Bild als Hintergrund gesetzt; fehlt es, bekommt
     das Element .slot-empty und zeigt den erwarteten Dateinamen. */
  document.querySelectorAll("[data-bg]").forEach((el) => {
    const src = el.dataset.bg;
    if (!src) return;
    const img = new Image();
    img.onload = () => {
      // img.src ist die absolute Adresse: Eine relative url() in einer CSS-Variablen würde
      // Chrome relativ zu css/style.css auflösen (css/img/… → 404).
      el.style.setProperty("--bg-img", `url("${img.src}")`);
      el.classList.add("slot-loaded");
    };
    img.onerror = () => el.classList.add("slot-empty");
    img.src = src;
  });

  /* 2. 3D: Modelle werden per fetch geladen – das geht nicht über file:// */
  const views = document.querySelectorAll(".model-view");
  if (views.length) {
    const fail = (msg) => {
      if (window.__ccShowroom === "ready") return;
      document.documentElement.classList.add("no-3d");
      views.forEach((v) => v.dataset.status || (v.dataset.status = msg));
    };
    if (location.protocol === "file:") {
      fail("3D-Ansicht braucht einen Webserver – siehe README");
    } else {
      setTimeout(() => fail("3D-Ansicht konnte nicht starten"), 8000);
    }
  }

  /* 3. Jahr */
  document.querySelectorAll("[data-year]").forEach((el) => {
    el.textContent = new Date().getFullYear();
  });

  /* 4. Bildansicht: Bilder in .gallery und alles mit data-zoomable öffnen sich per Klick groß.
     Bildunterschrift = data-caption, sonst aria-label. Pfeiltasten blättern innerhalb
     derselben Galerie bzw. desselben Abschnitts, Esc schließt. */
  const zoomables = [...document.querySelectorAll(".gallery > [data-bg], [data-zoomable][data-bg]")];
  if (zoomables.length && "HTMLDialogElement" in window) {
    const box = document.createElement("dialog");
    box.className = "lightbox";
    box.setAttribute("aria-label", "Bildansicht");
    box.innerHTML =
      '<img alt="">' +
      '<div class="lb-bar"><span class="lb-cap"></span><span class="lb-count"></span>' +
      '<button type="button" data-lb="-1" aria-label="Vorheriges Bild">←</button>' +
      '<button type="button" data-lb="1" aria-label="Nächstes Bild">→</button>' +
      '<button type="button" data-lb="close" aria-label="Schließen">Esc</button></div>';
    document.body.appendChild(box);
    const img = box.querySelector("img");
    let group = [];
    let index = 0;

    const show = (i) => {
      index = (i + group.length) % group.length;
      const el = group[index];
      img.src = el.dataset.bg;
      img.alt = el.getAttribute("aria-label") || "";
      box.querySelector(".lb-cap").textContent = el.dataset.caption || el.getAttribute("aria-label") || "";
      box.querySelector(".lb-count").textContent = group.length > 1 ? `${index + 1} / ${group.length}` : "";
      box.querySelectorAll("[data-lb='-1'], [data-lb='1']").forEach((b) => (b.hidden = group.length < 2));
    };
    const open = (el) => {
      const scope = el.closest(".gallery, section") || document.body;
      group = zoomables.filter((z) => scope.contains(z) && z.classList.contains("slot-loaded"));
      if (!group.length) return;
      show(Math.max(group.indexOf(el), 0));
      box.showModal();
    };

    zoomables.forEach((el) => {
      el.classList.add("zoomable");
      el.tabIndex = 0;
      el.addEventListener("click", () => el.classList.contains("slot-loaded") && open(el));
      el.addEventListener("keydown", (e) => {
        if ((e.key === "Enter" || e.key === " ") && el.classList.contains("slot-loaded")) {
          e.preventDefault();
          open(el);
        }
      });
    });
    box.addEventListener("click", (e) => {
      const action = e.target.dataset?.lb;
      if (action === "close" || e.target === box) box.close();
      else if (action) show(index + Number(action));
    });
    box.addEventListener("keydown", (e) => {
      if (e.key === "ArrowLeft") show(index - 1);
      if (e.key === "ArrowRight") show(index + 1);
    });
  }
})();
