import { DatePipe, DecimalPipe } from '@angular/common';
import { Component, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { RouterLink } from '@angular/router';
import { Observable, concat, forkJoin, map, of, switchMap } from 'rxjs';
import { vendorOf } from '../../core/device-text';
import { BytesPipe } from '../../core/format';
import { Device, NetworkApi } from '../../core/network-api';
import { rangeData } from '../../core/range-data';
import { Bounds } from '../../core/time-range';
import { LoadState } from '../../shared/load-state/load-state';

interface Row extends Device {
  /** Se ha visto en el periodo. */
  active: boolean;
  /** En el periodo, como atacante o como objetivo. `null` mientras se cuentan. */
  alerts: number | null;
}

@Component({
  selector: 'app-devices',
  standalone: true,
  imports: [BytesPipe, DatePipe, DecimalPipe, FormsModule, LoadState, RouterLink],
  templateUrl: './devices.html',
  styleUrl: './devices.scss',
})
export class Devices {
  private readonly api = inject(NetworkApi);
  readonly vendor = vendorOf;
  readonly source = rangeData((bounds) => this.load(bounds));

  readonly summary = computed(() => {
    const rows = this.source.data()?.rows ?? [];
    return {
      active: rows.filter((row) => row.active).length,
      unnamed: rows.filter((row) => !row.hostname).length,
      withAlerts: rows.some((row) => row.alerts === null)
        ? null
        : rows.filter((row) => row.alerts).length,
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

  private load(bounds: Bounds): Observable<{ rows: Row[]; total: number }> {
    return this.api.devices().pipe(
      switchMap(({ items, total }) => {
        const rows = items.map((device): Row => {
          const active = device.last_seen >= bounds.from && device.first_seen < bounds.to;
          // A quien no se ha visto en el periodo no se le piden: evita muchas peticiones.
          return { ...device, active, alerts: active ? null : 0 };
        });
        const counted = rows.map((row) =>
          row.alerts === 0
            ? of(row)
            : this.api
                .deviceAlerts(row.mac, bounds, 1)
                .pipe(map((page): Row => ({ ...row, alerts: page.total }))),
        );
        const complete = forkJoin(counted).pipe(map((loaded) => ({ rows: loaded, total })));
        // Las alertas tardan: al abrir o cambiar de rango, antes sale el inventario.
        const waiting = !rows.length || !this.source.data() || this.source.stale();
        return waiting ? concat(of({ rows, total }), complete) : complete;
      }),
    );
  }
}
