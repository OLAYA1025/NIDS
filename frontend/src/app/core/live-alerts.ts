import { Injectable, inject, signal } from '@angular/core';
import { EMPTY, Subject, auditTime, catchError, switchMap } from 'rxjs';
import { Alert, AlertsApi } from './alerts-api';

const RETRY_MS = 5000;

/** Los avisos en directo del backend (SSE) y cuántas alertas quedan sin mirar. */
@Injectable({ providedIn: 'root' })
export class LiveAlerts {
  private readonly api = inject(AlertsApi);
  private source: EventSource | null = null;
  private retry?: ReturnType<typeof setTimeout>;
  private readonly subject = new Subject<Alert | null>();
  private readonly recount = new Subject<void>();

  /** La alerta que cambia, o `null` si hay que volver a pedirlo todo. */
  readonly changes = this.subject.asObservable();
  readonly connected = signal(false);
  readonly newCount = signal<number | null>(null);

  constructor() {
    this.recount
      .pipe(
        // Un ataque puede traer muchos avisos seguidos.
        auditTime(300),
        switchMap(() => this.api.count({ status: 'nueva' }).pipe(catchError(() => EMPTY))),
      )
      .subscribe((count) => {
        if (this.source) this.newCount.set(count);
      });
  }

  start(): void {
    if (this.source) return;
    this.open();
    this.recount.next();
  }

  stop(): void {
    clearTimeout(this.retry);
    this.source?.close();
    this.source = null;
    this.connected.set(false);
    this.newCount.set(null);
  }

  private open(): void {
    const source = new EventSource('/api/v1/stream');
    this.source = source;
    source.onopen = () => {
      this.connected.set(true);
      // Lo que pasó mientras no había conexión no se repite.
      this.notify(null);
    };
    for (const name of ['alert.created', 'alert.updated']) {
      source.addEventListener(name, (event) => {
        this.notify(JSON.parse((event as MessageEvent<string>).data) as Alert);
      });
    }
    source.onerror = () => {
      this.connected.set(false);
      // Tras un corte el navegador reintenta solo, pero no si le responden con un error.
      if (source.readyState !== EventSource.CLOSED) return;
      // Si es que la sesión ha caducado, esta petición lleva al login.
      this.recount.next();
      this.retry = setTimeout(() => this.open(), RETRY_MS);
    };
  }

  private notify(change: Alert | null): void {
    this.recount.next();
    this.subject.next(change);
  }
}
