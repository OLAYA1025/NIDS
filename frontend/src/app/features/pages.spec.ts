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
import { ActivatedRoute, provideRouter } from '@angular/router';
import { Subject } from 'rxjs';
import { LiveAlerts } from '../core/live-alerts';
import { Destinations } from './destinations/destinations';
import { DeviceDetailPage } from './device/device';
import { Devices } from './devices/devices';
import { Overview } from './overview/overview';
import { Traffic } from './traffic/traffic';

registerLocaleData(localeEs);

const page = (items: unknown[], total = items.length) => ({ items, total, page: 1, page_size: 50 });
const hosts = page(
  [
    { ip: '192.168.50.52', up_bytes: 1_000_000, down_bytes: 3_000_000, total_bytes: 4_000_000 },
    { ip: '192.168.50.53', up_bytes: 0, down_bytes: 1_000_000, total_bytes: 1_000_000 },
  ],
  8,
);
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

const mac = '48:c3:5a:9b:21:07';
const route = { snapshot: { paramMap: new Map([['mac', mac]]) } };

describe('páginas con datos del backend', () => {
  let http: HttpTestingController;
  let fixture: ComponentFixture<unknown>;
  let element: HTMLElement;

  beforeEach(() => {
    TestBed.configureTestingModule({
      providers: [
        provideRouter([]),
        { provide: ActivatedRoute, useValue: route },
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
          ts: new Date(2026, 11, 3, 10, 1, 30).toISOString(),
          label: 'DDoS',
          role: 'destino',
          ip: '192.168.50.54',
          confidence: 0.925,
        },
      ]),
      '/traffic/top-hosts': hosts,
      '/alerts?PortScan': page([], 1),
      '/alerts?DoS': page([], 0),
      '/alerts?FuerzaBruta': page([], 2),
      '/alerts?DDoS': page([], 7),
    });
    expect(texts('.metric > strong')).toEqual(['9', '72', '8', '5 MB']);
    expect(texts('.donut strong')).toEqual(['10']);
    expect(texts('.dist-list b')).toEqual(['1', '0', '2', '7']);
    expect(texts('app-top-hosts b')).toEqual(['192.168.50.52', '192.168.50.53']);
    expect(element.querySelectorAll<HTMLElement>('.track i')[1].style.width).toBe('25%');
    expect(texts('app-alert-list .row')[0]).toContain('Varios orígenes → 192.168.50.54');
    expect(element.querySelectorAll('.peak-mark').length).toBe(1);
    const mark = element.querySelectorAll<HTMLElement>('.alert-mark');
    expect([...mark].map((m) => m.style.left)).toEqual(['75%']);
    const plot = element.querySelector('.plot')!;
    plot.dispatchEvent(new KeyboardEvent('keydown', { key: 'End' }));
    await fixture.whenStable();
    expect(texts('.tooltip')[0]).toContain('1 alerta de DDoS');
  });

  it('Tráfico', async () => {
    await open(Traffic, {
      '/traffic/series': series,
      '/traffic/top-hosts': hosts,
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
    // Lo exige la licencia de las bases de países y redes.
    expect(element.querySelector('.credit a')!.getAttribute('href')).toBe('https://db-ip.com');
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
    expect(texts('.device-name a')).toEqual(['tele']);
  });

  describe('un dispositivo', () => {
    it('enseña lo suyo', async () => {
      await open(DeviceDetailPage, {
        [`/devices/${mac}`]: {
          mac,
          ip: '192.168.50.52',
          hostname: 'portatil',
          vendor: 'Lenovo',
          first_seen: '2026-12-01T15:00:00Z',
          last_seen: '2026-12-03T15:00:00Z',
          total_bytes: 28_300_000_000,
          addresses: [
            { ip: '192.168.50.52', since: '2026-12-02T15:00:00Z', until: null },
            { ip: '192.168.50.60', since: '2026-12-01T15:00:00Z', until: '2026-12-02T15:00:00Z' },
          ],
        },
        [`/devices/${mac}/traffic`]: series,
        [`/devices/${mac}/conversations`]: page([], 0),
        [`/devices/${mac}/domains`]: page([
          { domain: 'example.org', queries: 7, last_ts: '2026-12-03T15:00:00Z' },
        ]),
        [`/devices/${mac}/alerts`]: page([]),
      });
      expect(texts('h1')).toEqual(['portatil']);
      expect(texts('.heading p')[0]).toContain('Lenovo');
      expect(texts('.stats strong').slice(2)).toEqual(['28,3 GB', '0']);
      expect(texts('tbody')[0]).toContain('No hay conversaciones');
      expect(texts('tbody')[1]).toContain('example.org');
      expect(texts('.address').length).toBe(2);
      expect(texts('.address')[1]).toContain('hasta el');
    });

    it('dice que no existe, sin echarle la culpa al backend', async () => {
      fixture = TestBed.createComponent(DeviceDetailPage);
      element = fixture.nativeElement;
      const sent = await vi.waitFor(() => http.expectOne(`/api/v1/devices/${mac}`));
      sent.flush('', { status: 404, statusText: 'Not Found' });
      await fixture.whenStable();
      expect(texts('h1')).toEqual(['No se encuentra el dispositivo']);
      expect(element.querySelector('[role=alert]')).toBeNull();
    });
  });

  it('enseña los dispositivos sin esperar a contar sus alertas', async () => {
    fixture = TestBed.createComponent(Devices);
    element = fixture.nativeElement;
    // Hace un minuto: el final del periodo no entra en él.
    const seen = new Date(Date.now() - 60_000).toISOString();
    const sent = await vi.waitFor(() => http.expectOne((r) => r.url === '/api/v1/devices'));
    sent.flush(
      page([{ mac: 'aa', hostname: 'movil', first_seen: seen, last_seen: seen, total_bytes: 1 }]),
    );
    await fixture.whenStable();
    expect(texts('tbody td:last-child')).toEqual(['…']);
    http.expectOne((r) => r.url === '/api/v1/devices/aa/alerts').flush(page([], 2));
    await fixture.whenStable();
    expect(texts('tbody td:last-child')).toEqual(['2']);
  });

  it('dice que no se ha podido y deja reintentar', async () => {
    fixture = TestBed.createComponent(Traffic);
    element = fixture.nativeElement;
    let sent: TestRequest[] = [];
    await vi.waitFor(() => {
      sent = http.match(() => true);
      expect(sent.length).toBe(3);
    });
    sent[0].flush('', { status: 502, statusText: 'Bad Gateway' });
    await fixture.whenStable();
    expect(texts('[role=alert]')[0]).toContain('No se han podido cargar');
    element.querySelector<HTMLButtonElement>('[role=alert] button')!.click();
    expect(http.match(() => true).length).toBe(3);
  });
});
