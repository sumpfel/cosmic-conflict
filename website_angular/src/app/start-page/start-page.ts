// Erzeugt von tools/port_from_website.py aus website/index.html
import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';
import { BgSlot } from '../shared/bg-slot';
import { Hangar } from '../showroom/hangar';
import { ModelView } from '../showroom/model-view';

@Component({
  imports: [RouterLink, BgSlot, Hangar, ModelView],
  selector: 'app-start-page',
  templateUrl: './start-page.html',
})
export class StartPage {}
