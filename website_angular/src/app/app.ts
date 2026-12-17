import { Component } from '@angular/core';
import { RouterLink, RouterOutlet } from '@angular/router';
import { SiteFooter } from './layout/site-footer';
import { SiteNav } from './layout/site-nav';
import { Lightbox } from './shared/lightbox';

@Component({
  imports: [RouterOutlet, RouterLink, SiteNav, SiteFooter, Lightbox],
  selector: 'app-root',
  styleUrl: './app.scss',
  templateUrl: './app.html',
})
export class App {}
