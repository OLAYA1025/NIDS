import { Routes } from '@angular/router';
import { authGuard } from './core/auth';
import { MainLayout } from './layout/main-layout/main-layout';
import { Login } from './features/login/login';
import { Overview } from './features/overview/overview';
import { Alerts } from './features/alerts/alerts';
import { Traffic } from './features/traffic/traffic';
import { Destinations } from './features/destinations/destinations';
import { DeviceDetailPage } from './features/device/device';
import { Devices } from './features/devices/devices';

export const routes: Routes = [
  { path: 'login', component: Login, title: 'Iniciar sesión | NIDS Monitor' },
  {
    path: '',
    component: MainLayout,
    canActivate: [authGuard],
    children: [
      { path: '', pathMatch: 'full', redirectTo: 'overview' },
      { path: 'overview', component: Overview, title: 'Resumen | NIDS Monitor' },
      { path: 'alerts', component: Alerts, title: 'Alertas | NIDS Monitor' },
      { path: 'traffic', component: Traffic, title: 'Tráfico | NIDS Monitor' },
      { path: 'destinations', component: Destinations, title: 'Destinos externos | NIDS Monitor' },
      { path: 'devices', component: Devices, title: 'Dispositivos | NIDS Monitor' },
      {
        path: 'devices/:mac',
        component: DeviceDetailPage,
        title: 'Dispositivo | NIDS Monitor',
      },
    ],
  },
  { path: '**', redirectTo: 'overview' },
];
