import { Routes } from '@angular/router';
import { CombatPage } from './combat-page/combat-page';
import { CommunityPage } from './community-page/community-page';
import { DownloadPage } from './download-page/download-page';
import { EntwicklungPage } from './entwicklung-page/entwicklung-page';
import { ErklaerungPage } from './erklaerung-page/erklaerung-page';
import { HostingPage } from './hosting-page/hosting-page';
import { KonzeptPage } from './konzept-page/konzept-page';
import { StartPage } from './start-page/start-page';
import { TeamPage } from './team-page/team-page';

export const routes: Routes = [
  { path: '', component: StartPage, title: 'Cosmic Conflict – Echtzeit-Strategie im All' },
  { path: 'download', component: DownloadPage, title: 'Download · Cosmic Conflict' },
  { path: 'erklaerung', component: ErklaerungPage, title: 'Erklärung · Cosmic Conflict' },
  { path: 'konzept', component: KonzeptPage, title: 'Konzept · Cosmic Conflict' },
  { path: 'entwicklung', component: EntwicklungPage, title: 'Entwicklung · Cosmic Conflict' },
  { path: 'combat', component: CombatPage, title: 'Combat · Cosmic Conflict' },
  { path: 'hosting', component: HostingPage, title: 'Hosting · Cosmic Conflict' },
  { path: 'community', component: CommunityPage, title: 'Community · Cosmic Conflict' },
  { path: 'team', component: TeamPage, title: 'Team · Cosmic Conflict' },

  // Unbekannte Adressen → Startseite
  { path: '**', redirectTo: '' },
];
