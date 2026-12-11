import { HttpErrorResponse } from '@angular/common/http';
import { Component, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Router } from '@angular/router';
import { Auth } from '../../core/auth';

@Component({
  selector: 'app-login',
  standalone: true,
  imports: [FormsModule],
  templateUrl: './login.html',
  styleUrl: './login.scss',
})
export class Login {
  private readonly auth = inject(Auth);
  private readonly router = inject(Router);

  readonly username = signal('');
  readonly password = signal('');
  readonly sending = signal(false);
  readonly error = signal('');

  async submit(): Promise<void> {
    if (this.sending()) return;
    if (!this.username().trim() || !this.password()) {
      this.error.set('Escribe tu usuario y tu contraseña.');
      return;
    }
    this.error.set('');
    this.sending.set(true);
    try {
      await this.auth.login(this.username(), this.password());
      await this.router.navigateByUrl('/overview');
    } catch (error) {
      this.error.set(explain(error));
    } finally {
      this.password.set('');
      this.sending.set(false);
    }
  }
}

function explain(error: unknown): string {
  const response = error instanceof HttpErrorResponse ? error : null;
  if (response?.status === 401) return 'Usuario o contraseña incorrectos.';
  if (response?.status === 429) {
    const seconds = response.headers.get('Retry-After');
    const wait = seconds ? `${seconds} segundos` : 'un momento';
    return `Demasiados intentos fallidos. Espera ${wait} y vuelve a probar.`;
  }
  return 'No se puede conectar con el backend. Comprueba que está arrancado.';
}
