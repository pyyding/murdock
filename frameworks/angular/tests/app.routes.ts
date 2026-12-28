import { Routes } from '@angular/router';

export const routes: Routes = [
  {
    path: internalRoutes.accounts.path,
    loadChildren: () => import('./pages/accounts/accounts-page.routes').then((m) => m.routes)
  },
  {
    canActivate: [AuthGuard],
    loadComponent: () => import('./pages/api/api-page.component').then((c) => c.GfApiPageComponent),
    path: 'api'
  },
  { path: 'about', component: AboutPageComponent },
  { path: '**', redirectTo: '' }
];

@Component({ selector: 'gf-about', templateUrl: './about.html' })
export class AboutPageComponent {
  public ngOnInit() {}
}

bootstrapApplication(GfAppComponent, {});
