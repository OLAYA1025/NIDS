import { Series } from '../../core/network-api';

const MINUTE = 60_000;
const SIZES = [1, 2, 5, 10, 15, 30, 60, 120, 180, 360, 720, 1440];

/** Un punto del gráfico: varios intervalos seguidos del backend, sumados. */
export interface Bucket {
  start: Date;
  end: Date;
  down: number;
  up: number;
  packets: number;
  /** Comienzo de los intervalos que el backend marca como pico. */
  peaks: Date[];
}

export function stepMs(series: Series): number {
  return series.step === 'hour' ? 60 * MINUTE : MINUTE;
}

/** Junta los intervalos en unos `max` trozos como mucho, cortados en horas locales redondas. */
export function bucketsOf(series: Series, max: number): Bucket[] {
  const step = stepMs(series);
  const minutes = (series.items.length * step) / MINUTE;
  const size = (SIZES.find((size) => minutes / size <= max) ?? 1440) * MINUTE;
  const buckets: Bucket[] = [];
  let current: number | undefined;
  for (const item of series.items) {
    const start = new Date(item.ts);
    const local = start.getTime() - start.getTimezoneOffset() * MINUTE;
    const key = Math.floor(local / size);
    if (key !== current) {
      current = key;
      buckets.push({ start, end: start, down: 0, up: 0, packets: 0, peaks: [] });
    }
    const bucket = buckets[buckets.length - 1];
    bucket.end = new Date(start.getTime() + step);
    bucket.down += item.down_bytes;
    bucket.up += item.up_bytes;
    bucket.packets += item.down_packets + item.up_packets;
    if (item.peak) bucket.peaks.push(start);
  }
  return buckets;
}

/** Cinco marcas de 0 a un número redondo que cubre `max`, de mayor a menor. */
export function ticksOf(max: number): number[] {
  const rough = Math.max(max, 4) / 4;
  const power = 10 ** Math.floor(Math.log10(rough));
  const step = [1, 2, 2.5, 5, 10].map((m) => m * power).find((step) => step >= rough)!;
  return [4, 3, 2, 1, 0].map((n) => n * step);
}
