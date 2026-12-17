import { Directive, ElementRef, afterNextRender, inject, input } from '@angular/core';
import { LightboxItem, LightboxState } from './lightbox';

const ZOOMABLE = '.gallery > [data-bg], [data-zoomable][data-bg]';

/**
 * Bild-Slot (ersetzt Teil 1 und 4 von website/js/main.js):
 *
 *   <div class="bg-slot" data-bg="img/start/hero.jpg"></div>
 *
 * Klappt das Laden, wird das Bild als Hintergrund gesetzt (--bg-img, .slot-loaded);
 * fehlt es, bekommt das Element .slot-empty und zeigt den erwarteten Dateinamen.
 *
 * Bilder direkt in einer .gallery und alles mit data-zoomable öffnen sich per Klick
 * in der Bildansicht (Bildunterschrift: data-caption, sonst aria-label).
 */
@Directive({ selector: '[data-bg]' })
export class BgSlot {
  readonly src = input.required<string>({ alias: 'data-bg' });

  constructor() {
    const el: HTMLElement = inject(ElementRef).nativeElement;
    const lightbox = inject(LightboxState);

    afterNextRender(() => {
      const src = this.src();
      if (!src) return;
      const img = new Image();
      img.onload = () => {
        // img.src ist die absolute Adresse – eine relative url() in einer CSS-Variablen
        // würde sonst relativ zum Stylesheet aufgelöst.
        el.style.setProperty('--bg-img', `url("${img.src}")`);
        el.classList.add('slot-loaded');
      };
      img.onerror = () => el.classList.add('slot-empty');
      img.src = src;

      if (!el.matches(ZOOMABLE)) return;
      el.classList.add('zoomable');
      el.tabIndex = 0;
      const open = () => {
        if (!el.classList.contains('slot-loaded')) return;
        // Blättern innerhalb derselben Galerie bzw. desselben Abschnitts
        const scope = el.closest('.gallery, section') ?? el.ownerDocument.body;
        const group = [...scope.querySelectorAll<HTMLElement>(ZOOMABLE)].filter((z) =>
          z.classList.contains('slot-loaded'),
        );
        lightbox.open(group.map(toItem), group.indexOf(el));
      };
      el.addEventListener('click', open);
      el.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          open();
        }
      });
    });
  }
}

function toItem(el: HTMLElement): LightboxItem {
  const label = el.getAttribute('aria-label') ?? '';
  return { src: el.dataset['bg'] ?? '', alt: label, caption: el.dataset['caption'] || label };
}
