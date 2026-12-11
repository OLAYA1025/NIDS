import { Injectable, signal } from '@angular/core';

export type RangeKey = '1h' | '24h' | '7d' | '30d';

/** Un rango cerrado, en ISO 8601 UTC. */
export interface Bounds {
  from: string;
  to: string;
}

const HOURS: Record<RangeKey, number> = { '1h': 1, '24h': 24, '7d': 24 * 7, '30d': 24 * 30 };

/** El rango elegido en la barra de arriba, común a todas las páginas. */
@Injectable({ providedIn: 'root' })
export class TimeRange {
  readonly selected = signal<RangeKey>('24h');

  /** El rango, contado hasta ahora mismo. */
  bounds(): Bounds {
    const now = Date.now();
    const from = now - HOURS[this.selected()] * 3_600_000;
    return { from: new Date(from).toISOString(), to: new Date(now).toISOString() };
  }
}
