import { Component, booleanAttribute, computed, inject, input, linkedSignal, signal } from '@angular/core';
import { ModelView } from './model-view';
import { Showroom } from './showroom';
import type { ModelInfo } from './manifest';

export interface HangarTab {
  filter: string;
  label: string;
}

const RES_DE = { metal: 'Metall', crystal: 'Kristall', gas: 'Gas' } as const;
const KIND_DE: Record<string, string> = {
  Kinetic: 'Kinetisch',
  Laser: 'Laser',
  Explosive: 'Explosiv',
  Plasma: 'Plasma',
  Ion: 'Ionen',
};
const fmt = (n?: number) => (n == null ? '–' : Number.isInteger(n) ? String(n) : n.toFixed(1));
const list = (s: string) => s.split(',').map((x) => x.trim()).filter(Boolean);

/**
 * Hangar: Liste links, großes Modell in der Mitte, Werte rechts.
 *
 *   <app-hangar keys="tank,fighter,bomber" start="tank" />
 *   <app-hangar categories="ground,ship" [tabs]="[{filter:'ground',label:'Boden'}, …]" teams />
 */
@Component({
  selector: 'app-hangar',
  imports: [ModelView],
  host: { class: 'hangar' },
  template: `
    <div class="hangar-side">
      @if (tabs().length) {
        <div class="hangar-tabs" role="tablist">
          @for (t of tabs(); track t.filter) {
            <button type="button" role="tab" [attr.aria-selected]="t.filter === filter()" (click)="filter.set(t.filter)">
              {{ t.label }}
            </button>
          }
        </div>
      } @else {
        <span class="label d-block mb-3">Auswahl</span>
      }
      <ul class="hangar-list">
        @for (m of shown(); track m.key; let i = $index) {
          <li>
            <button type="button" [attr.aria-pressed]="m.key === current()?.key" (click)="selected.set(m.key)">
              <span class="num">{{ pad(i + 1) }}</span>{{ m.name }}
            </button>
          </li>
        }
      </ul>
    </div>

    <app-model-view [model]="current()?.key" [team]="team()" spin="0.3" [lazy]="false" />

    <div class="hangar-info">
      <div class="hangar-specs">
        @if (current(); as m) {
          <h3 class="hangar-name">{{ m.name }}</h3>
          <dl class="spec">
            @for (row of rows(); track row[0]) {
              <div><dt>{{ row[0] }}</dt><dd>{{ row[1] }}</dd></div>
            }
          </dl>
        }
      </div>
      @if (teams()) {
        <span class="label d-block mt-4">Spielerfarbe</span>
        <div class="swatches">
          @for (c of colors(); track $index) {
            <button type="button" [attr.aria-label]="'Spielerfarbe ' + ($index + 1)"
                    [attr.aria-pressed]="$index === team()" [style.--swatch]="c" (click)="team.set($index)"></button>
          }
        </div>
      }
    </div>
  `,
})
export class Hangar {
  /** Feste Auswahl: Modellnamen, durch Komma getrennt */
  readonly keys = input('');
  /** Oder: alle Modelle dieser Kategorien (ground, ship, defence, sensors …) */
  readonly categories = input('');
  /** Optionale Reiter zum Filtern nach Kategorie */
  readonly tabs = input<HangarTab[]>([]);
  /** Welches Modell zuerst gezeigt wird */
  readonly start = input<string>();
  /** Spielerfarben-Auswahl anzeigen */
  readonly teams = input(false, { transform: booleanAttribute });

  private readonly showroom = inject(Showroom);

  protected readonly filter = linkedSignal(() => this.tabs()[0]?.filter ?? null);
  protected readonly team = signal(6);

  private readonly models = computed<ModelInfo[]>(() => {
    const manifest = this.showroom.manifest();
    if (!manifest) return [];
    const keys = list(this.keys());
    if (keys.length) {
      const byKey = new Map(manifest.models.map((m) => [m.key, m]));
      return keys.map((k) => byKey.get(k)).filter((m): m is ModelInfo => !!m);
    }
    const cats = list(this.categories());
    return manifest.models.filter((m) => cats.includes(m.category));
  });

  protected readonly shown = computed(() => {
    const f = this.filter();
    return f ? this.models().filter((m) => m.category === f) : this.models();
  });

  /** Gewähltes Modell; springt beim Filterwechsel auf das Startmodell bzw. das erste. */
  protected readonly selected = linkedSignal<ModelInfo[], string | undefined>({
    source: this.shown,
    computation: (shown) => (shown.find((m) => m.key === this.start()) ?? shown[0])?.key,
  });

  protected readonly current = computed(() => this.shown().find((m) => m.key === this.selected()));

  protected readonly colors = computed(() =>
    (this.showroom.manifest()?.playerColors ?? []).map((c) => `rgb(${c.join(',')})`),
  );

  protected readonly rows = computed(() => {
    const m = this.current();
    if (!m) return [];
    const w = m.weapon;
    const cost = m.cost
      ? (['metal', 'crystal', 'gas'] as const)
          .filter((r) => m.cost![r])
          .map((r) => `${m.cost![r]} ${RES_DE[r]}`)
          .join(' · ')
      : '–';
    return [
      ['Typ', m.categoryLabel],
      ['Hülle', fmt(m.hp)],
      ['Tempo', m.speed ? fmt(m.speed) + ' m/s' : '–'],
      ['Waffe', w ? `${KIND_DE[w.kind ?? ''] ?? w.kind ?? ''} ${fmt(w.damage)} / ${fmt(w.range)} m` : '–'],
      ['Ziele', w ? [w.ground && 'Boden', w.space && 'All'].filter(Boolean).join(' + ') : '–'],
      ['Kosten', cost],
    ] as const;
  });

  protected pad(n: number): string {
    return String(n).padStart(2, '0');
  }
}
