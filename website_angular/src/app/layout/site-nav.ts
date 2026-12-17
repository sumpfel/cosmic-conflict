import { Component, DOCUMENT, inject } from '@angular/core';
import { ViewportScroller } from '@angular/common';
import { takeUntilDestroyed, toSignal } from '@angular/core/rxjs-interop';
import { NavigationEnd, Router, RouterLink, RouterLinkActive } from '@angular/router';
import { filter, map } from 'rxjs';

/** Unterseiten im Menü „Erklärung“ */
const EXPLAIN = ['/erklaerung', '/konzept', '/entwicklung', '/combat', '/hosting'];

@Component({
  selector: 'app-site-nav',
  imports: [RouterLink, RouterLinkActive],
  templateUrl: './site-nav.html',
})
export class SiteNav {
  private readonly router = inject(Router);
  private readonly document = inject(DOCUMENT);

  /** „Erklärung“ hervorheben, wenn eine ihrer Unterseiten offen ist */
  protected readonly inExplain = toSignal(
    this.router.events.pipe(
      filter((e) => e instanceof NavigationEnd),
      map((e) => EXPLAIN.some((p) => e.urlAfterRedirects.split(/[?#]/)[0] === p)),
    ),
    { initialValue: false },
  );

  constructor() {
    // Beim Springen zu #ankern Platz für die feste Navbar lassen (wie scroll-padding im CSS)
    inject(ViewportScroller).setOffset(() => [
      0,
      (this.document.querySelector('.cc-nav') as HTMLElement | null)?.offsetHeight ?? 0,
    ]);

    // Auf dem Handy das aufgeklappte Menü nach einem Klick wieder schließen
    this.router.events.pipe(filter((e) => e instanceof NavigationEnd), takeUntilDestroyed()).subscribe(() => {
      const el = this.document.getElementById('mainNav');
      const bs = (this.document.defaultView as { bootstrap?: any } | null)?.bootstrap;
      if (el?.classList.contains('show')) bs?.Collapse.getOrCreateInstance(el).hide();
    });
  }
}
