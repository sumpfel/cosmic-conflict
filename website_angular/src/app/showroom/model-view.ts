import {
  Component,
  DestroyRef,
  ElementRef,
  afterNextRender,
  booleanAttribute,
  computed,
  effect,
  inject,
  input,
  numberAttribute,
  signal,
} from '@angular/core';
import { Showroom } from './showroom';
import type { ShowroomView, ViewMode } from './manifest';

/**
 * Ein 3D-Modell aus dem Spiel, ziehbar zum Drehen.
 *
 *   <app-model-view model="tank" spin="0.3" angle="35" pitch="18" zoom="1.3" />
 *
 * Der Modellname steht danach in `name()`, z. B. für eine Bildunterschrift:
 *   <app-model-view #v model="tank" /> … {{ v.name() }}
 */
@Component({
  selector: 'app-model-view',
  template: '',
  // Eigenes Element ist sonst „inline“ – das alte <div class="model-view"> war ein Block
  styles: ':host { display: block; }',
  host: {
    class: 'model-view',
    '[attr.data-status]': 'status()',
  },
})
export class ModelView {
  /** Modellname wie in assets/3d/manifest.json */
  readonly model = input<string>();
  /** Umdrehungen pro 10 s, 0 = steht */
  readonly spin = input(0.35, { transform: numberAttribute });
  /** Spielerfarbe (Index in playerColors) – 6 = Orange, passt zur Akzentfarbe */
  readonly team = input(6, { transform: numberAttribute });
  /** Startwinkel in Grad */
  readonly angle = input(35, { transform: numberAttribute });
  /** Kamerahöhe in Grad */
  readonly pitch = input(16, { transform: numberAttribute });
  /** größer/kleiner */
  readonly zoom = input(1.15, { transform: numberAttribute });
  /** Modell erst laden, wenn es in die Nähe des Bildschirms kommt */
  readonly lazy = input(true, { transform: booleanAttribute });
  readonly mode = input<ViewMode>('pbr');

  private readonly showroom = inject(Showroom);
  private readonly el: HTMLElement = inject(ElementRef).nativeElement;
  private readonly view = signal<ShowroomView | null>(null);
  private readonly near = signal(false);

  /** Anzeigename des Modells (aus dem Manifest, sonst der Schlüssel). */
  readonly name = computed(() => {
    const key = this.model();
    return this.showroom.manifest()?.models.find((m) => m.key === key)?.name ?? key;
  });

  protected readonly status = computed(() =>
    this.showroom.failed() ? '3D-Ansicht konnte nicht starten' : null,
  );

  constructor() {
    const destroyRef = inject(DestroyRef);

    afterNextRender(() => {
      let core: Awaited<ReturnType<Showroom['start']>> | undefined;
      let destroyed = false;
      let observer: IntersectionObserver | undefined;

      if (this.lazy()) {
        observer = new IntersectionObserver(
          (entries) => {
            if (entries.some((e) => e.isIntersecting)) {
              observer!.disconnect();
              this.near.set(true);
            }
          },
          { rootMargin: '400px 0px' },
        );
        observer.observe(this.el);
      } else {
        this.near.set(true);
      }

      this.showroom
        .start()
        .then((c) => {
          if (destroyed) return;
          core = c;
          this.view.set(
            c.createView(this.el, {
              spin: this.spin(),
              team: this.team(),
              angle: this.angle(),
              pitch: this.pitch(),
              zoom: this.zoom(),
            }),
          );
        })
        .catch(() => {});

      destroyRef.onDestroy(() => {
        destroyed = true;
        observer?.disconnect();
        const v = this.view();
        if (core && v) core.removeView(v);
      });
    });

    effect(() => {
      const v = this.view();
      const key = this.model();
      if (v && key && this.near()) v.setModel(key);
    });
    effect(() => this.view()?.setTeam(this.team()));
    effect(() => this.view()?.setMode(this.mode()));
  }
}
