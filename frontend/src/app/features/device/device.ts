import { DatePipe, DecimalPipe } from '@angular/common';
import { HttpErrorResponse } from '@angular/common/http';
import { Component, computed, inject } from '@angular/core';
import { ActivatedRoute, RouterLink } from '@angular/router';
import { auditTime, catchError, forkJoin, map, of, throwError } from 'rxjs';
import { vendorOf } from '../../core/device-text';
import { BytesPipe } from '../../core/format';
import { LiveAlerts } from '../../core/live-alerts';
import { MAX_PAGE_SIZE, NetworkApi } from '../../core/network-api';
import { rangeData } from '../../core/range-data';
import { AlertList } from '../../shared/alert-list/alert-list';
import { LoadState } from '../../shared/load-state/load-state';
import { TrafficChart } from '../../shared/traffic-chart/traffic-chart';

const TOP = 10;

@Component({
  selector: 'app-device-detail',
  standalone: true,
  imports: [AlertList, BytesPipe, DatePipe, DecimalPipe, LoadState, RouterLink, TrafficChart],
  templateUrl: './device.html',
  styleUrl: './device.scss',
})
export class DeviceDetailPage {
  private readonly api = inject(NetworkApi);
  readonly mac = inject(ActivatedRoute).snapshot.paramMap.get('mac') ?? '';
  readonly vendor = vendorOf;

  readonly source = rangeData(
    (bounds) =>
      forkJoin({
        device: this.api.device(this.mac),
        series: this.api.deviceSeries(this.mac, bounds),
        conversations: this.api.deviceConversations(this.mac, bounds, TOP),
        domains: this.api.deviceDomains(this.mac, bounds, TOP),
        alerts: this.api.deviceAlerts(this.mac, bounds, MAX_PAGE_SIZE),
      }).pipe(
        map((found) => ({ found })),
        catchError((error: HttpErrorResponse) =>
          // 404: no existe. 400: la dirección no lleva una MAC.
          [400, 404].includes(error.status) ? of({ found: null }) : throwError(() => error),
        ),
      ),
    inject(LiveAlerts).changes.pipe(auditTime(2000)),
  );
  readonly recent = computed(() => this.source.data()?.found?.alerts.items.slice(0, TOP) ?? []);
}
