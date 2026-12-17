import { DOCUMENT, Injectable, PLATFORM_ID, inject, signal } from '@angular/core';
import { isPlatformBrowser } from '@angular/common';
import type { ShowroomCore } from './showroom-core';
import type { Manifest } from './manifest';

/**
 * Startet den 3D-Showroom einmal pro Seite, und zwar erst, wenn eine
 * Komponente ihn braucht. three.js wird dafür nachgeladen (eigener Chunk).
 * Auf dem Server (SSR/Prerender) passiert nichts.
 */
@Injectable({ providedIn: 'root' })
export class Showroom {
  private readonly browser = isPlatformBrowser(inject(PLATFORM_ID));
  private readonly document = inject(DOCUMENT);
  private core?: Promise<ShowroomCore>;

  /** manifest.json, sobald geladen (sonst null). */
  readonly manifest = signal<Manifest | null>(null);
  /** true, wenn WebGL oder das Laden fehlgeschlagen ist. */
  readonly failed = signal(false);

  start(): Promise<ShowroomCore> {
    if (!this.browser) return Promise.reject(new Error('Showroom läuft nur im Browser'));
    this.core ??= import('./showroom-core')
      .then((m) => m.createShowroom())
      .then((core) => {
        this.manifest.set(core.manifest);
        this.document.documentElement.classList.add('has-3d');
        return core;
      })
      .catch((err) => {
        console.warn('3D-Ansicht konnte nicht starten', err);
        this.failed.set(true);
        this.document.documentElement.classList.add('no-3d');
        throw err;
      });
    return this.core;
  }
}
