import { Signal, inject, signal } from '@angular/core';
import { takeUntilDestroyed, toObservable } from '@angular/core/rxjs-interop';
import { EMPTY, Observable, Subject, catchError, merge, switchMap, tap, timer } from 'rxjs';
import { Bounds, TimeRange } from './time-range';

const REFRESH_MS = 60_000;

export interface RangeData<T> {
  /** `null` hasta que llega la primera respuesta. */
  data: Signal<T | null>;
  /** Lo que hay en `data` es de un rango anterior. */
  stale: Signal<boolean>;
  failed: Signal<boolean>;
  retry(): void;
}

/**
 * Los datos del rango elegido. Se piden otra vez al cambiarlo, cada minuto y
 * cuando avisa `refresh`. Hay que llamarla al construir el componente.
 */
export function rangeData<T>(
  load: (bounds: Bounds) => Observable<T>,
  refresh: Observable<unknown> = EMPTY,
): RangeData<T> {
  const range = inject(TimeRange);
  const data = signal<T | null>(null);
  const stale = signal(false);
  const failed = signal(false);
  const retries = new Subject<void>();

  toObservable(range.selected)
    .pipe(
      tap(() => stale.set(true)),
      switchMap(() => merge(timer(0, REFRESH_MS), retries, refresh)),
      switchMap(() =>
        load(range.bounds()).pipe(
          catchError(() => {
            failed.set(true);
            return EMPTY;
          }),
        ),
      ),
      takeUntilDestroyed(),
    )
    .subscribe((value) => {
      data.set(value);
      stale.set(false);
      failed.set(false);
    });

  return { data, stale, failed, retry: () => retries.next() };
}
