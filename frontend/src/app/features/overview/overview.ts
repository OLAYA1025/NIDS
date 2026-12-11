import { DecimalPipe } from '@angular/common';
import { Component, computed, inject } from '@angular/core';
import { RouterLink } from '@angular/router';
import { auditTime, forkJoin } from 'rxjs';
import { AlertLabel, AlertsApi } from '../../core/alerts-api';
import { BytesPipe } from '../../core/format';
import { LiveAlerts } from '../../core/live-alerts';
import { MAX_PAGE_SIZE, NetworkApi } from '../../core/network-api';
import { rangeData } from '../../core/range-data';
import { AlertList } from '../../shared/alert-list/alert-list';
import { LoadState } from '../../shared/load-state/load-state';
import { TopHosts } from '../../shared/top-hosts/top-hosts';
import { TrafficChart } from '../../shared/traffic-chart/traffic-chart';

const RECENT_ALERTS = 8;
const HOSTS = 5;
const CLASSES: { label: AlertLabel; color: string }[] = [
  { label: 'PortScan', color: '#3b82f6' },
  { label: 'DoS', color: '#c98500' },
  { label: 'FuerzaBruta', color: '#9085e9' },
  { label: 'DDoS', color: '#e0525a' },
];

@Component({
  selector: 'app-overview',
  standalone: true,
  imports: [AlertList, BytesPipe, DecimalPipe, LoadState, RouterLink, TopHosts, TrafficChart],
  templateUrl: './overview.html',
  styleUrl: './overview.scss',
})
export class Overview {
  private readonly network = inject(NetworkApi);
  private readonly alerts = inject(AlertsApi);

  readonly source = rangeData(
    (bounds) =>
      forkJoin({
        overview: this.network.overview(bounds),
        series: this.network.series(bounds),
        hosts: this.network.topHosts(bounds, HOSTS),
        alerts: this.alerts.list(bounds, 1, MAX_PAGE_SIZE),
        counts: forkJoin(CLASSES.map(({ label }) => this.alerts.count({ ...bounds, label }))),
      }),
    // Un ataque puede traer muchos avisos seguidos.
    inject(LiveAlerts).changes.pipe(auditTime(2000)),
  );

  readonly recent = computed(() => this.source.data()?.alerts.items.slice(0, RECENT_ALERTS) ?? []);
  readonly classes = computed(() => {
    const counts = this.source.data()?.counts ?? [];
    return CLASSES.map((item, index) => ({ ...item, count: counts[index] ?? 0 }));
  });
  readonly alertTotal = computed(() => this.classes().reduce((sum, { count }) => sum + count, 0));
  readonly donut = computed(() => {
    const total = this.alertTotal();
    if (!total) return '#29384c';
    let end = 0;
    const slices = this.classes().map(({ color, count }) => {
      const start = end;
      end += (count / total) * 100;
      return `${color} ${start}% ${end}%`;
    });
    return `conic-gradient(${slices.join(', ')})`;
  });
}
