import { Component, OnDestroy, OnInit, computed, inject, signal } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { Router, RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';
import { EMPTY, catchError, map, switchMap, timer } from 'rxjs';
import { DatePipe } from '@angular/common';
import { Auth } from '../../core/auth';
import { LiveAlerts } from '../../core/live-alerts';
import { NetworkApi } from '../../core/network-api';
import { RangeKey, TimeRange } from '../../core/time-range';

const HEALTH_MS = 60_000;
/** nfstream corta los flujos a los 2 minutos: con 10 sin nada, algo no va. */
const SILENCE_MS = 10 * 60_000;

@Component({
  selector: 'app-main-layout',
  standalone: true,
  imports: [DatePipe, RouterLink, RouterLinkActive, RouterOutlet],
  templateUrl: './main-layout.html',
  styleUrl: './main-layout.scss',
})
export class MainLayout implements OnInit, OnDestroy {
  private readonly auth = inject(Auth);
  private readonly router = inject(Router);
  readonly live = inject(LiveAlerts);
  readonly range = inject(TimeRange);
  private readonly url = toSignal(this.router.events.pipe(map(() => this.router.url)), {
    initialValue: this.router.url,
  });
  /** Alertas tiene sus propios filtros de fecha. */
  readonly showRange = computed(() => !this.url().startsWith('/alerts'));
  private readonly api = inject(NetworkApi);
  /** Si el backend no contesta no dice nada: eso ya lo avisan las páginas. */
  private readonly health = toSignal(
    timer(0, HEALTH_MS).pipe(
      switchMap(() => this.api.health().pipe(catchError(() => EMPTY))),
      map(({ database, ingest }) => {
        const times = ingest.map((file) => Date.parse(file.last_data_ts ?? '')).filter((t) => t);
        const last = times.length ? Math.max(...times) : null;
        return { database, last, silent: !last || Date.now() - last > SILENCE_MS };
      }),
    ),
  );
  readonly problem = computed(() => {
    const health = this.health();
    return health && (health.database === 'error' || health.silent) ? health : null;
  });
  readonly username = this.auth.username;
  readonly initials = computed(() => (this.username() ?? '').slice(0, 2).toUpperCase());
  readonly logoutFailed = signal(false);
  menuOpen = false;

  ngOnInit(): void {
    this.live.start();
  }

  ngOnDestroy(): void {
    this.live.stop();
  }

  closeMenu(): void {
    this.menuOpen = false;
  }

  async logout(): Promise<void> {
    this.logoutFailed.set(false);
    try {
      await this.auth.logout();
    } catch {
      this.logoutFailed.set(true);
      return;
    }
    await this.router.navigateByUrl('/login');
  }

  onRangeChange(event: Event): void {
    this.range.selected.set((event.target as HTMLSelectElement).value as RangeKey);
  }
}
