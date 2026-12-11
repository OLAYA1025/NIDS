import { signal } from '@angular/core';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { Subject, of, throwError } from 'rxjs';
import { Alert, AlertFilter, AlertsApi } from '../../core/alerts-api';
import { LiveAlerts } from '../../core/live-alerts';
import { Alerts } from './alerts';

function alert(overrides: Partial<Alert> = {}): Alert {
  return {
    alert_id: 'a1',
    ts: '2026-12-03T23:31:01.000Z',
    label: 'PortScan',
    role: 'origen',
    ip: '192.168.50.200',
    target: null,
    flows: 20,
    confidence: 0.95,
    first_ts: '2026-12-03T23:31:00.000Z',
    last_ts: '2026-12-03T23:31:01.000Z',
    dst_ports: [80],
    peers: 1,
    status: 'nueva',
    attackers: { total: 1, ips: ['192.168.50.200'] },
    targets: { total: 1, ips: ['192.168.50.52'] },
    ...overrides,
  };
}

const page = <T>(items: T[], total = items.length) => ({ items, page: 1, page_size: 50, total });

describe('Alerts', () => {
  const api = {
    list: vi.fn(),
    count: vi.fn(),
    flows: vi.fn(),
    events: vi.fn(),
    changeStatus: vi.fn(),
    addNote: vi.fn(),
    exportUrl: vi.fn(),
  };
  let changes: Subject<Alert | null>;
  let fixture: ComponentFixture<Alerts>;
  let component: Alerts;
  let html: HTMLElement;

  beforeEach(async () => {
    vi.resetAllMocks();
    api.list.mockReturnValue(of(page([alert()], 120)));
    api.count.mockImplementation((filter: AlertFilter) =>
      of({ nueva: 70, revisada: 1, falsa_alarma: 0 }[filter.status!]),
    );
    api.flows.mockReturnValue(of(page([])));
    api.events.mockReturnValue(of(page([])));
    changes = new Subject();
    TestBed.configureTestingModule({
      imports: [Alerts],
      providers: [
        { provide: AlertsApi, useValue: api },
        { provide: LiveAlerts, useValue: { changes, connected: signal(true) } },
      ],
    });
    fixture = TestBed.createComponent(Alerts);
    component = fixture.componentInstance;
    html = fixture.nativeElement;
    await fixture.whenStable();
  });

  const rows = () => html.querySelectorAll('.alert-row').length;

  it('muestra las alertas y los totales del backend', () => {
    expect(rows()).toBe(1);
    const totals = [...html.querySelectorAll('.summary-card strong')].map((e) => e.textContent);
    expect(totals).toEqual(['71', '70', '1', '0']);
    expect(html.textContent).toContain('120 resultados');
    expect(html.textContent).toContain('Página 1 de 3');
  });

  it('pide la página siguiente, y al filtrar vuelve a la primera', () => {
    component.goTo(2);
    expect(api.list).toHaveBeenLastCalledWith(expect.anything(), 2);
    component.statusFilter.set('nueva');
    component.applyFilters();
    expect(api.list).toHaveBeenLastCalledWith(expect.objectContaining({ status: 'nueva' }), 1);
  });

  it('si la página se ha quedado vacía, va a la última que existe', () => {
    api.list.mockImplementation((_: AlertFilter, n: number) =>
      of(n > 2 ? page([], 60) : page([alert()], 60)),
    );
    component.goTo(3);
    expect(component.page()).toBe(2);
    expect(component.alerts().length).toBe(1);
  });

  it('el día «hasta» entra entero, en hora local', () => {
    component.fromDate.set('2026-12-01');
    component.toDate.set('2026-12-03');
    component.applyFilters();
    expect(api.list).toHaveBeenLastCalledWith(
      expect.objectContaining({
        from: new Date(2026, 11, 1).toISOString(),
        to: new Date(2026, 11, 4).toISOString(),
      }),
      1,
    );
  });

  it('con las fechas al revés avisa y no pregunta al backend', async () => {
    api.list.mockClear();
    component.fromDate.set('2026-12-03');
    component.toDate.set('2026-12-01');
    component.applyFilters();
    await fixture.whenStable();
    expect(api.list).not.toHaveBeenCalled();
    expect(html.textContent).toContain('posterior');
  });

  it.each([
    ['192.168.50', undefined],
    ['999.1.1.1', undefined],
    ['192.168.50.1', '192.168.50.1'],
    [' fe80::1 ', 'fe80::1'],
  ])('filtra por IP solo cuando está completa: "%s"', async (text, sent) => {
    component.ipFilter.set(text);
    component.applyFilters();
    await fixture.whenStable();
    expect(api.list.mock.lastCall![0].ip).toBe(sent);
    expect(html.textContent!.includes('IP completa')).toBe(sent === undefined);
  });

  it('se actualiza sola cuando llega un aviso', async () => {
    api.list.mockReturnValue(of(page([alert(), alert({ alert_id: 'a2' })])));
    changes.next(alert({ alert_id: 'a2' }));
    await vi.waitFor(() => expect(rows()).toBe(2));
  });

  it('si no puede cargar, lo dice y deja reintentar', async () => {
    api.list.mockReturnValue(throwError(() => new Error('sin conexión')));
    component.applyFilters();
    await fixture.whenStable();
    const banner = html.querySelector('[role=alert]')!;
    expect(banner.textContent).toContain('No se han podido cargar');
    api.list.mockReturnValue(of(page([alert()])));
    banner.querySelector('button')!.click();
    await fixture.whenStable();
    expect(html.querySelector('[role=alert]')).toBeNull();
  });

  it('marca la alerta con la nota y vuelve a pedir el historial', async () => {
    component.openAlert(alert());
    component.note.set('  copia de seguridad ');
    api.changeStatus.mockReturnValue(of(alert({ status: 'falsa_alarma' })));
    api.events.mockClear();
    await component.updateStatus('falsa_alarma');
    expect(api.changeStatus).toHaveBeenCalledWith('a1', 'falsa_alarma', 'copia de seguridad');
    expect(component.selected()!.status).toBe('falsa_alarma');
    expect(component.note()).toBe('');
    expect(api.events).toHaveBeenCalledWith('a1');
  });

  it('si no se pudo guardar, lo dice y conserva la nota', async () => {
    component.openAlert(alert());
    component.note.set('importante');
    api.addNote.mockReturnValue(throwError(() => new Error('sin conexión')));
    await component.addNote();
    await fixture.whenStable();
    expect(component.note()).toBe('importante');
    expect(html.querySelector('.detail-drawer [role=alert]')!.textContent).toContain('guardar');
  });

  it('la respuesta de una alerta no se mezcla con la siguiente que se abre', () => {
    const slow = new Subject<ReturnType<typeof page>>();
    api.flows.mockReturnValueOnce(slow);
    component.openAlert(alert());
    component.openAlert(alert({ alert_id: 'a2' }));
    slow.next(page([{ flow_id: 'de-la-primera' }]));
    slow.complete();
    expect(component.flows()).toEqual([]);
  });

  it('no descarga un fichero vacío', async () => {
    api.count.mockReturnValue(of(0));
    await component.exportJsonl();
    await fixture.whenStable();
    expect(html.querySelector('.toast-info')!.textContent).toContain('No hay alertas revisadas');
    expect(api.exportUrl).not.toHaveBeenCalled();
  });

  describe('objetivo y atacante', () => {
    it('usa el objetivo que da el detector', () => {
      const a = alert({ target: '192.168.50.1', targets: { total: 0, ips: [] } });
      expect(component.target(a)).toBe('192.168.50.1');
    });

    it('con un solo destino, dice cuál es', () => {
      expect(component.target(alert())).toBe('192.168.50.52');
    });

    it('con un destino cuya IP aún no se sabe, dice "1 destino"', () => {
      expect(component.target(alert({ targets: { total: 1, ips: [] } }))).toBe('1 destino');
    });

    it('con varios, dice cuántos', () => {
      const targets = { total: 3, ips: ['192.168.50.10', '192.168.50.11'] };
      expect(component.target(alert({ targets }))).toBe('3 destinos');
    });

    it('con role destino, la IP de la alerta es el objetivo', () => {
      const a = alert({ role: 'destino', ip: '192.168.50.52', label: 'DDoS' });
      a.attackers = { total: 4, ips: [] };
      expect(component.target(a)).toBe('192.168.50.52');
      expect(component.actor(a)).toBe('Varios orígenes');
    });
  });
});
