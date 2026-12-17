// Erzeugt von tools/port_from_website.py aus website/entwicklung.html
import { Component, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { BgSlot } from '../shared/bg-slot';
import { ModelView } from '../showroom/model-view';
import type { ViewMode } from '../showroom/manifest';

@Component({
  imports: [RouterLink, BgSlot, ModelView],
  selector: 'app-entwicklung-page',
  templateUrl: './entwicklung-page.html',
})
export class EntwicklungPage {
  /** Darstellung von #pipeView (Textur / Clay / Drahtgitter) */
  protected readonly pipeViewMode = signal<ViewMode>('pbr');
}
