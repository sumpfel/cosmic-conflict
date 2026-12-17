// Erzeugt von tools/port_from_website.py aus website/combat.html
import { Component, computed, inject } from '@angular/core';
import { RouterLink } from '@angular/router';
import { BgSlot } from '../shared/bg-slot';
import { Hangar } from '../showroom/hangar';
import { ModelView } from '../showroom/model-view';
import { Showroom } from '../showroom/showroom';

@Component({
  imports: [RouterLink, BgSlot, Hangar, ModelView],
  selector: 'app-combat-page',
  templateUrl: './combat-page.html',
})
export class CombatPage {
  private readonly showroom = inject(Showroom);

  /** Tabelle „Wer trifft wen?“: alle bewaffneten Einheiten aus den Spieldaten */
  protected readonly armed = computed(() => (this.showroom.manifest()?.models ?? []).filter((m) => m.weapon));

  protected fmt(n: number): string {
    return Number.isInteger(n) ? String(n) : n.toFixed(1);
  }
}
