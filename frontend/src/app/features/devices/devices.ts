import { DatePipe, DecimalPipe } from '@angular/common';
import { Component, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Observable, forkJoin, map, of, switchMap } from 'rxjs';
import { BytesPipe } from '../../core/format';
import { Device, NetworkApi } from '../../core/network-api';
import { rangeData } from '../../core/range-data';
import { Bounds } from '../../core/time-range';
import { LoadState } from '../../shared/load-state/load-state';

interface Row extends Device {
  /** Se ha visto en el periodo. */
  active: boolean;
  /** En el periodo, como atacante o como objetivo. */
  alerts: number;
}

@Component({
  selector: 'app-devices',
  standalone: true,
  imports: [BytesPipe, DatePipe, DecimalPipe, FormsModule, LoadState],
  templateUrl: './devices.html',
  styleUrl: './devices.scss',
})
export class Devices {
  private readonly api = inject(NetworkApi);
  readonly source = rangeData((bounds) => this.load(bounds));

  readonly summary = computed(() => {
    const rows = this.source.data()?.rows ?? [];
    return {
      active: rows.filter((row) => row.active).length,
      unnamed: rows.filter((row) => !row.hostname).length,
      withAlerts: rows.filter((row) => row.alerts > 0).length,
    };
  });

  readonly query = signal('');
  readonly activity = signal<'todos' | 'vistos' | 'no-vistos'>('todos');
  readonly rows = computed(() => {
    const query = this.query().trim().toLowerCase();
    const activity = this.activity();
    return (this.source.data()?.rows ?? []).filter(
      (row) =>
        (activity === 'todos' || row.active === (activity === 'vistos')) &&
        [row.hostname, row.ip, row.mac, row.vendor].some((text) =>
          (text ?? '').toLowerCase().includes(query),
        ),
    );
  });

  vendor(device: Device): string {
    return device.vendor ?? (device.random_mac ? 'MAC aleatoria' : 'Desconocido');
  }

  private load(bounds: Bounds): Observable<{ rows: Row[]; total: number }> {
    return this.api.devices().pipe(
      switchMap(({ items, total }) => {
        if (!items.length) return of({ rows: [], total });
        const rows = items.map((device) => {
          const active = device.last_seen >= bounds.from && device.first_seen < bounds.to;
          // A quien no se ha visto en el periodo no se le piden: evita muchas peticiones.
          const alerts = active
            ? this.api.deviceAlerts(device.mac, bounds).pipe(map((page) => page.total))
            : of(0);
          return alerts.pipe(map((count): Row => ({ ...device, active, alerts: count })));
        });
        return forkJoin(rows).pipe(map((loaded) => ({ rows: loaded, total })));
      }),
    );
  }
}
