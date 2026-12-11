import { Component, OnDestroy, OnInit, computed, inject, signal } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { Router, RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';
import { map } from 'rxjs';
import { Auth } from '../../core/auth';
import { LiveAlerts } from '../../core/live-alerts';
import { RangeKey, TimeRange } from '../../core/time-range';

@Component({
  selector: 'app-main-layout',
  standalone: true,
  imports: [RouterLink, RouterLinkActive, RouterOutlet],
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
