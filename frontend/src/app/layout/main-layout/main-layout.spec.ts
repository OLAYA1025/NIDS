import { signal } from '@angular/core';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { Router, provideRouter } from '@angular/router';
import { Subject } from 'rxjs';
import { Auth } from '../../core/auth';
import { LiveAlerts } from '../../core/live-alerts';
import { Health, NetworkApi } from '../../core/network-api';
import { TimeRange } from '../../core/time-range';
import { MainLayout } from './main-layout';

describe('MainLayout', () => {
  const auth = { username: signal<string | null>('ana'), logout: vi.fn() };
  const live = {
    newCount: signal<number | null>(null),
    connected: signal(false),
    start: vi.fn(),
    stop: vi.fn(),
  };
  const health = new Subject<Health>();
  let fixture: ComponentFixture<MainLayout>;
  let page: HTMLElement;

  beforeEach(async () => {
    vi.resetAllMocks();
    TestBed.configureTestingModule({
      imports: [MainLayout],
      providers: [
        provideRouter([]),
        { provide: Auth, useValue: auth },
        { provide: LiveAlerts, useValue: live },
        { provide: NetworkApi, useValue: { health: () => health } },
      ],
    });
    vi.spyOn(TestBed.inject(Router), 'navigateByUrl').mockResolvedValue(true);
    fixture = TestBed.createComponent(MainLayout);
    page = fixture.nativeElement;
    await fixture.whenStable();
  });

  const logout = async () => {
    page.querySelector<HTMLButtonElement>('button.sidebar-link')!.click();
    await fixture.whenStable();
  };

  it('shows who is logged in', () => {
    const avatar = page.querySelector('.user-avatar')!;
    expect(avatar.textContent).toBe('AN');
    expect(avatar.getAttribute('title')).toBe('ana');
  });

  it('listens for alerts while it is open and shows how many are new', async () => {
    expect(live.start).toHaveBeenCalled();
    expect(page.querySelector('.nav-count')).toBeNull();
    live.newCount.set(70);
    live.connected.set(true);
    await fixture.whenStable();
    expect(page.querySelector('.nav-count')!.textContent).toBe('70');
    expect(page.querySelector('.connection-card')!.textContent).toContain('Avisos en directo');
    fixture.destroy();
    expect(live.stop).toHaveBeenCalled();
  });

  it('changes the range for every page', async () => {
    const select = page.querySelector<HTMLSelectElement>('.range-control select')!;
    expect(select.value).toBe('24h');
    select.value = '7d';
    select.dispatchEvent(new Event('change'));
    expect(TestBed.inject(TimeRange).selected()).toBe('7d');
  });

  it.each([
    ['datos recientes', 'ok', [3, 60], null],
    ['datos viejos', 'ok', [30, 60], 'No llegan datos nuevos'],
    ['ningún dato', 'ok', [], 'Todavía no ha llegado'],
    ['base de datos caída', 'error', [], 'no puede leer la base de datos'],
  ] as const)('dice si no llegan datos: %s', async (_, database, minutesAgo, text) => {
    const at = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
    const ingest = minutesAgo.map((minutes) => ({ file: 'f', last_data_ts: at(minutes) }));
    // El reloj de la primera petición es un temporizador de 0 ms.
    await vi.waitFor(() => expect(health.observed).toBe(true));
    health.next({ database, ingest: [...ingest, { file: 'vacío', last_data_ts: null }] });
    await fixture.whenStable();
    const notice = page.querySelector('.data-notice')?.textContent ?? null;
    if (text) expect(notice).toContain(text);
    else expect(notice).toBeNull();
  });

  it('goes to the login page after logging out', async () => {
    auth.logout.mockResolvedValue(undefined);
    await logout();
    expect(TestBed.inject(Router).navigateByUrl).toHaveBeenCalledWith('/login');
  });

  it('says so when it could not log out', async () => {
    auth.logout.mockRejectedValue(new Error('sin conexión'));
    await logout();
    expect(TestBed.inject(Router).navigateByUrl).not.toHaveBeenCalled();
    expect(page.querySelector('.sidebar [role=alert]')!.textContent).toContain('No se pudo');
  });
});
