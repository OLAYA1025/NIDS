import { HttpClient, HttpErrorResponse, HttpInterceptorFn } from '@angular/common/http';
import { Injectable, inject, signal } from '@angular/core';
import { CanActivateFn, Router } from '@angular/router';
import { catchError, firstValueFrom, throwError } from 'rxjs';

const AUTH_URL = '/api/v1/auth';

interface CurrentUser {
  username: string;
}

/** La sesión. La lleva una cookie `HttpOnly`: aquí solo se sabe quién ha entrado. */
@Injectable({ providedIn: 'root' })
export class Auth {
  private readonly http = inject(HttpClient);
  private readonly user = signal<string | null>(null);
  readonly username = this.user.asReadonly();

  async login(username: string, password: string): Promise<void> {
    const body = { username, password };
    const user = await firstValueFrom(this.http.post<CurrentUser>(`${AUTH_URL}/login`, body));
    this.user.set(user.username);
  }

  async logout(): Promise<void> {
    try {
      await firstValueFrom(this.http.post(`${AUTH_URL}/logout`, null));
    } catch (error) {
      // Con un 401 la sesión ya estaba cerrada. Con otro error sigue abierta.
      if (!isUnauthenticated(error)) throw error;
    }
    this.forget();
  }

  /** Si hay sesión. Al recargar la página hay que preguntárselo al backend. */
  async hasSession(): Promise<boolean> {
    if (this.user()) return true;
    try {
      const user = await firstValueFrom(this.http.get<CurrentUser>(`${AUTH_URL}/me`));
      this.user.set(user.username);
      return true;
    } catch {
      return false;
    }
  }

  forget(): void {
    this.user.set(null);
  }
}

export const authGuard: CanActivateFn = async () => {
  const router = inject(Router);
  return (await inject(Auth).hasSession()) || router.parseUrl('/login');
};

/** Lleva al login cuando la sesión caduca con el panel abierto. */
export const sessionInterceptor: HttpInterceptorFn = (request, next) => {
  // Las rutas de la sesión tratan su propio 401.
  if (request.url.startsWith(AUTH_URL)) return next(request);
  const auth = inject(Auth);
  const router = inject(Router);
  return next(request).pipe(
    catchError((error: unknown) => {
      if (isUnauthenticated(error)) {
        auth.forget();
        void router.navigateByUrl('/login');
      }
      return throwError(() => error);
    }),
  );
};

function isUnauthenticated(error: unknown): boolean {
  return error instanceof HttpErrorResponse && error.status === 401;
}
