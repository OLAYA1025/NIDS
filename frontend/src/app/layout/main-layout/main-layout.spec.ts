import { signal } from '@angular/core';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { Router, provideRouter } from '@angular/router';
import { Auth } from '../../core/auth';
import { LiveAlerts } from '../../core/live-alerts';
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
