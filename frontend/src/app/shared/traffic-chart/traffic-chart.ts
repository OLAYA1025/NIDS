import { DatePipe, DecimalPipe } from '@angular/common';
import { Component, computed, input, signal } from '@angular/core';
import { BytesPipe } from '../../core/format';
import { Alert } from '../../core/alerts-api';
import { Series } from '../../core/network-api';
import { bucketsOf, ticksOf } from './buckets';

const MAX_BUCKETS = { area: 125, bars: 32 };
const DAY_MS = 86_400_000;
const PEAKS_SHOWN = 3;

/** Tráfico entrante y saliente a lo largo del rango, con los picos del backend. */
@Component({
  selector: 'app-traffic-chart',
  imports: [BytesPipe, DatePipe, DecimalPipe],
  templateUrl: './traffic-chart.html',
  styleUrl: './traffic-chart.scss',
})
export class TrafficChart {
  readonly series = input.required<Series>();
  readonly kind = input<'area' | 'bars'>('area');

  /** Las alertas que se marcan en el gráfico. */
  readonly alerts = input<Pick<Alert, 'ts' | 'label'>[]>([]);

  readonly active = signal<number | null>(null);
  readonly buckets = computed(() => bucketsOf(this.series(), MAX_BUCKETS[this.kind()]));
  readonly empty = computed(() => this.buckets().every((b) => b.down + b.up === 0));
  readonly ticks = computed(() =>
    ticksOf(Math.max(...this.buckets().map((b) => Math.max(b.down, b.up)))),
  );
  readonly activeBucket = computed(() => {
    const index = this.active();
    return index === null ? null : (this.buckets()[index] ?? null);
  });
  /** De cada trozo, cuántas alertas hay de cada clase. */
  readonly alertCounts = computed(() => {
    const buckets = this.buckets();
    const counts = buckets.map(() => new Map<string, number>());
    for (const { ts, label } of this.alerts()) {
      const time = Date.parse(ts);
      const index = buckets.findIndex((b) => +b.start <= time && time < +b.end);
      if (index >= 0) counts[index].set(label, (counts[index].get(label) ?? 0) + 1);
    }
    return counts;
  });
  readonly activeAlerts = computed(() => [...(this.alertCounts()[this.active() ?? -1] ?? [])]);
  readonly hasPeaks = computed(() => this.buckets().some((b) => b.peaks.length > 0));

  /** Con más de un día, las horas sueltas no dicen de qué día son. */
  readonly longRange = computed(() => {
    const buckets = this.buckets();
    if (!buckets.length) return false;
    return buckets[buckets.length - 1].end.getTime() - buckets[0].start.getTime() > 1.5 * DAY_MS;
  });
  readonly axisFormat = computed(() => (this.longRange() ? 'd MMM' : 'HH:mm'));
  readonly axisLabels = computed(() => {
    const starts = this.buckets().map((bucket, index) => ({
      date: bucket.start,
      x: this.x(index),
    }));
    // En los rangos largos, una etiqueta donde empieza cada día.
    const labels = this.longRange()
      ? starts.filter(({ date }, i) => i > 0 && date.getDate() !== starts[i - 1].date.getDate())
      : starts;
    const every = Math.ceil(labels.length / 8);
    return labels.filter((_, index) => index % every === 0);
  });

  readonly downLine = computed(() => this.line((b) => b.down));
  readonly upLine = computed(() => this.line((b) => b.up));
  readonly downArea = computed(() => {
    const last = this.buckets().length - 1;
    return last < 0 ? '' : `${this.downLine()}L${this.x(last)} 100L${this.x(0)} 100Z`;
  });

  /** Centro de un trozo, en % del ancho. */
  x(index: number): number {
    return ((index + 0.5) / this.buckets().length) * 100;
  }

  /** Altura de un valor, en % del alto. */
  height(bytes: number): number {
    return (bytes / this.ticks()[0]) * 100;
  }

  shownPeaks(peaks: Date[]): Date[] {
    return peaks.slice(0, PEAKS_SHOWN);
  }

  point(event: PointerEvent): void {
    const { left, width } = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const index = Math.floor(((event.clientX - left) / width) * this.buckets().length);
    this.active.set(Math.min(Math.max(index, 0), this.buckets().length - 1));
  }

  move(event: KeyboardEvent): void {
    const last = this.buckets().length - 1;
    const from = this.active();
    const next = {
      ArrowLeft: Math.max((from ?? last + 1) - 1, 0),
      ArrowRight: Math.min((from ?? -1) + 1, last),
      Home: 0,
      End: last,
    }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    this.active.set(next);
  }

  private line(value: (bucket: { down: number; up: number }) => number): string {
    return this.buckets()
      .map((b, index) => `${index ? 'L' : 'M'}${this.x(index)} ${100 - this.height(value(b))}`)
      .join('');
  }
}
