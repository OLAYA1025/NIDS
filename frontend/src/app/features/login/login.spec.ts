import { HttpErrorResponse, HttpHeaders } from '@angular/common/http';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { Router } from '@angular/router';
import { Auth } from '../../core/auth';
import { Login } from './login';

describe('Login', () => {
  const auth = { login: vi.fn() };
  const router = { navigateByUrl: vi.fn() };
  let fixture: ComponentFixture<Login>;
  let page: HTMLElement;

  beforeEach(async () => {
    vi.resetAllMocks();
    TestBed.configureTestingModule({
      imports: [Login],
      providers: [
        { provide: Auth, useValue: auth },
        { provide: Router, useValue: router },
      ],
    });
    fixture = TestBed.createComponent(Login);
    page = fixture.nativeElement;
    await fixture.whenStable();
  });

  async function submit(username: string, password: string): Promise<void> {
    for (const [id, value] of Object.entries({ username, password })) {
      const input = page.querySelector<HTMLInputElement>(`#${id}`)!;
      input.value = value;
      input.dispatchEvent(new Event('input'));
    }
    page.querySelector('form')!.dispatchEvent(new Event('submit'));
    await fixture.whenStable();
  }

  const error = () => page.querySelector('[role=alert]')?.textContent?.trim();

  it('logs in and opens the panel', async () => {
    auth.login.mockResolvedValue(undefined);
    await submit('ana', 'una clave larga');
    expect(auth.login).toHaveBeenCalledWith('ana', 'una clave larga');
    expect(router.navigateByUrl).toHaveBeenCalledWith('/overview');
    expect(error()).toBeUndefined();
  });

  it('does not call the backend with empty fields', async () => {
    await submit('ana', '');
    expect(auth.login).not.toHaveBeenCalled();
    expect(error()).toContain('Escribe');
  });

  it.each([
    [401, 'Usuario o contraseña incorrectos'],
    [429, '30 segundos'],
    [504, 'No se puede conectar'],
  ])('explains a %i', async (status, message) => {
    const headers = new HttpHeaders({ 'Retry-After': '30' });
    // Como en la red, la respuesta tarda más que la pantalla en actualizarse.
    auth.login.mockImplementation(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
      throw new HttpErrorResponse({ status, headers });
    });
    await submit('ana', 'otra clave');
    await vi.waitFor(() => expect(error()).toContain(message));
    expect(router.navigateByUrl).not.toHaveBeenCalled();
    // Se puede volver a intentar, sin la contraseña anterior.
    await vi.waitFor(() => expect(page.querySelector('button')!.disabled).toBe(false));
    const password = page.querySelector<HTMLInputElement>('#password')!;
    await vi.waitFor(() => expect(password.value).toBe(''));
  });
});
