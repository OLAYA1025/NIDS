import { registerLocaleData } from '@angular/common';
import localeEs from '@angular/common/locales/es';
import { provideHttpClient } from '@angular/common/http';
import {
  HttpTestingController,
  TestRequest,
  provideHttpClientTesting,
} from '@angular/common/http/testing';
import { LOCALE_ID, Type } from '@angular/core';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { Subject } from 'rxjs';
import { LiveAlerts } from '../core/live-alerts';
import { Destinations } from './destinations/destinations';
import { Devices } from './devices/devices';
import { Overview } from './overview/overview';
import { Traffic } from './traffic/traffic';

registerLocaleData(localeEs);

const page = (items: unknown[], total = items.length) => ({ items, total, page: 1, page_size: 50 });
const series = {
  step: 'minute',
  items: [
    { down: 3_000_000, up: 750_000, peak: true },
    { down: 1_000_000, up: 250_000, peak: false },
  ].map(({ down, up, peak }, index) => ({
    ts: new Date(2026, 11, 3, 10, index).toISOString(),
    down_bytes: down,
    up_bytes: up,
    down_packets: 1000,
    up_packets: 500,
    peak,
  })),
};

describe('páginas con datos del backend', () => {
  let http: HttpTestingController;
  let fixture: ComponentFixture<unknown>;
  let element: HTMLElement;

  beforeEach(() => {
    TestBed.configureTestingModule({
      providers: [
        provideRouter([]),
        provideHttpClient(),
        provideHttpClientTesting(),
        { provide: LOCALE_ID, useValue: 'es' },
        { provide: LiveAlerts, useValue: { changes: new Subject() } },
      ],
    });
    http = TestBed.inject(HttpTestingController);
  });

  /** Abre la página y contesta a cada dirección con lo que diga `answers`. */
  async function open(component: Type<unknown>, answers: Record<string, unknown>): Promise<void> {
    fixture = TestBed.createComponent(component);
    element = fixture.nativeElement;
    let sent: TestRequest[] = [];
    await vi.waitFor(() => {
      sent = http.match(() => true);
      expect(sent.length).toBeGreaterThan(0);
    });
    while (sent.length) {
      for (const request of sent) {
        const path = request.request.url.replace('/api/v1', '');
        const label = request.request.params.get('label');
        const answer = answers[label ? `${path}?${label}` : path];
        expect(answer, `${path} ${label ?? ''}`).toBeDefined();
        request.flush(answer as object);
      }
      sent = http.match(() => true);
    }
    await fixture.whenStable();
  }

  const texts = (selector: string) =>
    [...element.querySelectorAll(selector)].map((e) => e.textContent!.trim().replace(/\s+/g, ' '));

  async function type(text: string): Promise<void> {
    const input = element.querySelector('input')!;
    input.value = text;
    input.dispatchEvent(new Event('input'));
    await fixture.whenStable();
  }

  it('Resumen', async () => {
    await open(Overview, {
      '/overview': {
        attacks: 9,
        new_alerts: 72,
        active_devices: 8,
        traffic: { up_bytes: 1_000_000, down_bytes: 4_000_000, total_bytes: 5_000_000 },
      },
      '/traffic/series': series,
      '/alerts': page([
        {
          alert_id: 'a1',
          ts: '2026-12-03T15:00:00Z',
          label: 'DDoS',
          role: 'destino',
          ip: '192.168.50.54',
          confidence: 0.925,
        },
      ]),
      '/alerts?PortScan': page([], 1),
      '/alerts?DoS': page([], 0),
      '/alerts?FuerzaBruta': page([], 2),
      '/alerts?DDoS': page([], 7),
    });
    expect(texts('.metric > strong')).toEqual(['9', '72', '8', '5 MB']);
    expect(texts('.donut strong')).toEqual(['10']);
    expect(texts('.dist-list b')).toEqual(['1', '0', '2', '7']);
    expect(texts('.recent-row')[0]).toContain('Varios orígenes → 192.168.50.54');
    expect(element.querySelectorAll('.peak-mark').length).toBe(1);
  });

  it('Tráfico', async () => {
    await open(Traffic, {
      '/traffic/series': series,
      '/traffic/top-conversations': page(
        [
          {
            src_ip: '192.168.50.50',
            dst_ip: '203.0.113.9',
            flows: 12,
            src2dst_bytes: 1500,
            dst2src_bytes: 2_000_000,
            total_bytes: 2_001_500,
          },
        ],
        340,
      ),
    });
    expect(texts('.stats strong')).toEqual(['5 MB', '3.000', '340', '500 kbps']);
    expect(texts('.stats em')[3]).toBe('En un minuto: 3 dic, 10:00');
    expect(texts('tbody td')).toEqual([
      '192.168.50.50',
      '203.0.113.9',
      '12',
      '1,5 kB',
      '2 MB',
      '2 MB',
    ]);
  });

  it('Destinos, con el resto de países junto y el buscador', async () => {
    const country = (code: string | null, total_bytes: number) => ({
      code,
      name: code && `País ${code}`,
      ips: 2,
      total_bytes,
    });
    const domain = (name: string) => ({
      domain: name,
      queries: 5,
      devices: 1,
      last_ts: '2026-12-03T15:00:00Z',
    });
    await open(Destinations, {
      '/destinations/countries': page(
        [
          ['US', 50],
          ['DE', 20],
          [null, 10],
          ['BR', 8],
          ['CO', 6],
          ['FR', 4],
          ['ES', 2],
        ].map(([code, bytes]) => country(code as string | null, bytes as number)),
      ),
      '/destinations/asns': page([{ asn: null, organization: null, ips: 14, total_bytes: 100 }]),
      '/destinations/domains': page([domain('cdn.example.org'), domain('example.net')]),
    });
    expect(texts('.stats strong')).toEqual(['6', '14', '0', '2']);
    expect(texts('.country b')).toEqual([
      'País US',
      'País DE',
      'País desconocido',
      'País BR',
      'País CO',
      'Otros',
    ]);
    expect(texts('.country strong').map((text) => parseInt(text))).toEqual([50, 20, 10, 8, 6, 6]);
    expect(texts('.flag')[0]).toBe('🇺🇸');
    expect(texts('.missing').length).toBe(1);
    expect(texts('.missing')[0]).toContain('NIDS_GEOIP_ASN');
    await type('CDN');
    expect(texts('tbody td:first-child')).toEqual(['cdn.example.org']);
  });

  it('Dispositivos, sin pedir las alertas de los que no se han visto', async () => {
    const device = (mac: string, hostname: string | null, daysAgo: number, random = false) => ({
      mac,
      ip: '192.168.50.50',
      hostname,
      vendor: null,
      random_mac: random,
      first_seen: '2026-01-01T00:00:00.000Z',
      last_seen: new Date(Date.now() - daysAgo * 86_400_000 - 1000).toISOString(),
      total_bytes: 1000,
    });
    await open(Devices, {
      '/devices': page([
        device('aa', 'movil', 0),
        device('bb', null, 0, true),
        device('cc', 'tele', 4),
      ]),
      '/devices/aa/alerts': page([{}], 3),
      '/devices/bb/alerts': page([], 0),
    });
    expect(texts('.stats strong')).toEqual(['3', '2', '1', '1']);
    expect(texts('tbody td:nth-child(4)')).toEqual(['Desconocido', 'MAC aleatoria', 'Desconocido']);
    expect(texts('tbody td:last-child')).toEqual(['3', '0', '0']);
    await type('TELE');
    expect(texts('.device-name b')).toEqual(['tele']);
  });

  it('dice que no se ha podido y deja reintentar', async () => {
    fixture = TestBed.createComponent(Traffic);
    element = fixture.nativeElement;
    let sent: TestRequest[] = [];
    await vi.waitFor(() => {
      sent = http.match(() => true);
      expect(sent.length).toBe(2);
    });
    sent[0].flush('', { status: 502, statusText: 'Bad Gateway' });
    await fixture.whenStable();
    expect(texts('[role=alert]')[0]).toContain('No se han podido cargar');
    element.querySelector<HTMLButtonElement>('[role=alert] button')!.click();
    expect(http.match(() => true).length).toBe(2);
  });
});
