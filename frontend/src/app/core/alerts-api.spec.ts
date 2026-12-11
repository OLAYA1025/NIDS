import { provideHttpClient } from '@angular/common/http';
import { HttpTestingController, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { AlertsApi } from './alerts-api';

describe('AlertsApi', () => {
  let api: AlertsApi;
  let http: HttpTestingController;

  beforeEach(() => {
    TestBed.configureTestingModule({
      providers: [provideHttpClient(), provideHttpClientTesting()],
    });
    api = TestBed.inject(AlertsApi);
    http = TestBed.inject(HttpTestingController);
  });

  afterEach(() => http.verify());

  it('asks only for the filters that are set', () => {
    api.list({ status: 'nueva', ip: '192.168.50.1', label: undefined }, 2).subscribe();
    const { request } = http.expectOne((r) => r.url === '/api/v1/alerts');
    expect(request.params.toString()).toBe('status=nueva&ip=192.168.50.1&page=2&page_size=50');
  });

  it('counts without downloading the alerts', () => {
    let count = 0;
    api.count({ status: 'revisada' }).subscribe((total) => (count = total));
    const sent = http.expectOne('/api/v1/alerts?status=revisada&page=1&page_size=1');
    sent.flush({ items: [], page: 1, page_size: 1, total: 72 });
    expect(count).toBe(72);
  });

  it('sends the status with the note only if there is one', () => {
    api.changeStatus('a1', 'revisada', '').subscribe();
    const plain = http.expectOne('/api/v1/alerts/a1').request;
    expect(plain.method).toBe('PATCH');
    expect(plain.body).toEqual({ status: 'revisada' });
    api.changeStatus('a1', 'falsa_alarma', 'copia de seguridad').subscribe();
    const noted = http.expectOne('/api/v1/alerts/a1').request;
    expect(noted.body).toEqual({ status: 'falsa_alarma', note: 'copia de seguridad' });
  });

  it('builds the export address with the dates', () => {
    expect(api.exportUrl({})).toBe('/api/v1/alerts/export');
    expect(api.exportUrl({ from: '2026-12-01T05:00:00.000Z' })).toBe(
      '/api/v1/alerts/export?from=2026-12-01T05:00:00.000Z',
    );
  });
});
