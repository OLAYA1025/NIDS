import { Component, OnDestroy, OnInit, computed, inject, signal } from '@angular/core';
import { Router, RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';
import { Auth } from '../../core/auth';
import { LiveAlerts } from '../../core/live-alerts';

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
  readonly username = this.auth.username;
  readonly initials = computed(() => (this.username() ?? '').slice(0, 2).toUpperCase());
  readonly logoutFailed = signal(false);
  menuOpen = false;
  selectedRange = '24h';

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
    this.selectedRange = (event.target as HTMLSelectElement).value;
  }
}
