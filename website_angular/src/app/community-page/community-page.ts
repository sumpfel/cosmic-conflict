// Erzeugt von tools/port_from_website.py aus website/community.html
import { Component } from '@angular/core';
import { RouterLink } from '@angular/router';
import { BgSlot } from '../shared/bg-slot';
import { ModelView } from '../showroom/model-view';

@Component({
  imports: [RouterLink, BgSlot, ModelView],
  selector: 'app-community-page',
  templateUrl: './community-page.html',
})
export class CommunityPage {}
