import { Component, ElementRef, Injectable, computed, effect, inject, signal, viewChild } from '@angular/core';

export interface LightboxItem {
  src: string;
  alt: string;
  caption: string;
}

/** Zustand der Bildansicht; geöffnet wird sie von der BgSlot-Direktive. */
@Injectable({ providedIn: 'root' })
export class LightboxState {
  readonly items = signal<LightboxItem[]>([]);
  readonly index = signal(0);

  open(items: LightboxItem[], index: number): void {
    if (!items.length) return;
    this.items.set(items);
    this.index.set(Math.max(index, 0));
  }

  step(by: number): void {
    const n = this.items().length;
    if (n) this.index.update((i) => (i + by + n) % n);
  }

  close(): void {
    this.items.set([]);
  }
}

/**
 * Bildansicht (Lightbox), ersetzt Teil 4 von website/js/main.js.
 * Steht einmal in app.html; Bilder in einer .gallery und alles mit data-zoomable
 * öffnen sich per Klick groß. Pfeiltasten blättern, Esc schließt.
 */
@Component({
  selector: 'app-lightbox',
  template: `
    <dialog #box class="lightbox" aria-label="Bildansicht" (close)="state.close()" (click)="onClick($event)" (keydown)="onKey($event)">
      @if (current(); as item) {
        <img [src]="item.src" [alt]="item.alt">
        <div class="lb-bar">
          <span class="lb-cap">{{ item.caption }}</span>
          <span class="lb-count">{{ count() > 1 ? state.index() + 1 + ' / ' + count() : '' }}</span>
          <button type="button" aria-label="Vorheriges Bild" [hidden]="count() < 2" (click)="state.step(-1)">←</button>
          <button type="button" aria-label="Nächstes Bild" [hidden]="count() < 2" (click)="state.step(1)">→</button>
          <button type="button" aria-label="Schließen" (click)="box.close()">Esc</button>
        </div>
      }
    </dialog>
  `,
})
export class Lightbox {
  protected readonly state = inject(LightboxState);
  private readonly box = viewChild.required<ElementRef<HTMLDialogElement>>('box');

  protected readonly count = computed(() => this.state.items().length);
  protected readonly current = computed(() => this.state.items()[this.state.index()]);

  constructor() {
    effect(() => {
      const dialog = this.box().nativeElement;
      if (this.count() && !dialog.open) dialog.showModal();
      if (!this.count() && dialog.open) dialog.close();
    });
  }

  protected onClick(e: MouseEvent): void {
    // Klick auf den abgedunkelten Rand schließt
    if (e.target === this.box().nativeElement) this.box().nativeElement.close();
  }

  protected onKey(e: KeyboardEvent): void {
    if (e.key === 'ArrowLeft') this.state.step(-1);
    if (e.key === 'ArrowRight') this.state.step(1);
  }
}
