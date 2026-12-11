import { signal } from '@angular/core';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { Router, provideRouter } from '@angular/router';
import { Auth } from '../../core/auth';
import { MainLayout } from './main-layout';

describe('MainLayout', () => {
  const auth = { username: signal<string | null>('ana'), logout: vi.fn() };
  let fixture: ComponentFixture<MainLayout>;
  let page: HTMLElement;

  beforeEach(async () => {
    vi.resetAllMocks();
    TestBed.configureTestingModule({
      imports: [MainLayout],
      providers: [provideRouter([]), { provide: Auth, useValue: auth }],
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
