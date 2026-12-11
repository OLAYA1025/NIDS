import { HttpClient, provideHttpClient, withInterceptors } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { Component } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { Router, provideRouter } from '@angular/router';
import { Auth, authGuard, sessionInterceptor } from './auth';

@Component({ template: '' })
class Blank {}

const unauthenticated = { status: 401, statusText: 'Unauthorized' };

describe('Auth', () => {
  let auth: Auth;
  let http: HttpTestingController;
  let router: Router;

  beforeEach(() => {
    TestBed.configureTestingModule({
      providers: [
        provideHttpClient(withInterceptors([sessionInterceptor])),
        provideHttpClientTesting(),
        provideRouter([
          { path: 'login', component: Blank },
          { path: 'overview', component: Blank, canActivate: [authGuard] },
        ]),
      ],
    });
    auth = TestBed.inject(Auth);
    http = TestBed.inject(HttpTestingController);
    router = TestBed.inject(Router);
  });

  afterEach(() => http.verify());

  async function login(): Promise<void> {
    const done = auth.login('ana', 'una clave larga');
    const request = http.expectOne('/api/v1/auth/login');
    expect(request.request.method).toBe('POST');
    expect(request.request.body).toEqual({ username: 'ana', password: 'una clave larga' });
    request.flush({ username: 'ana' });
    await done;
  }

  it('remembers who logged in and lets them through', async () => {
    await login();
    expect(auth.username()).toBe('ana');
    await router.navigateByUrl('/overview');
    expect(router.url).toBe('/overview');
  });

  it('recovers the session after reloading the page', async () => {
    const navigation = router.navigateByUrl('/overview');
    await vi.waitFor(() => http.expectOne('/api/v1/auth/me').flush({ username: 'ana' }));
    await navigation;
    expect(router.url).toBe('/overview');
    expect(auth.username()).toBe('ana');
  });

  it.each([unauthenticated, { status: 504, statusText: 'Gateway Timeout' }])(
    'sends to the login page when the session cannot be confirmed (%o)',
    async (failure) => {
      const navigation = router.navigateByUrl('/overview');
      await vi.waitFor(() => http.expectOne('/api/v1/auth/me').flush(null, failure));
      await navigation;
      expect(router.url).toBe('/login');
    },
  );

  it('goes back to the login page when the session expires', async () => {
    await login();
    await router.navigateByUrl('/overview');
    TestBed.inject(HttpClient)
      .get('/api/v1/alerts')
      .subscribe({ error: () => undefined });
    http.expectOne('/api/v1/alerts').flush(null, unauthenticated);
    await vi.waitFor(() => expect(router.url).toBe('/login'));
    expect(auth.username()).toBeNull();
  });

  it('closes the session in the backend', async () => {
    await login();
    const done = auth.logout();
    http.expectOne('/api/v1/auth/logout').flush(null, { status: 204, statusText: 'No Content' });
    await done;
    expect(auth.username()).toBeNull();
  });

  it('treats an already expired session as closed', async () => {
    await login();
    const done = auth.logout();
    http.expectOne('/api/v1/auth/logout').flush(null, unauthenticated);
    await done;
    expect(auth.username()).toBeNull();
  });

  it('does not pretend to have logged out when the backend does not answer', async () => {
    await login();
    const done = auth.logout();
    http.expectOne('/api/v1/auth/logout').flush(null, { status: 504, statusText: 'Timeout' });
    await expect(done).rejects.toBeTruthy();
    expect(auth.username()).toBe('ana');
  });
});
