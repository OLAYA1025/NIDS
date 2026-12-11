import { Alerts } from './alerts';

type Alert = Alerts['alerts'][number];
type Flow = Alert['sample_flows'][number];

function flow(flow_id: string, dst_ip: string): Flow {
  return {
    flow_id,
    ts: '2026-12-03T23:31:00.000Z',
    src_ip: '192.168.50.200',
    src_port: 40000,
    dst_ip,
    dst_port: 80,
    protocol: 6,
    label: 'PortScan',
    confidence: 0.95,
  };
}

function alert(overrides: Partial<Alert>): Alert {
  return {
    alert_id: 'test-alert',
    ts: '2026-12-03T23:31:01.000Z',
    type: 'agregada',
    label: 'PortScan',
    role: 'origen',
    ip: '192.168.50.200',
    flows: 0,
    confidence: 0.95,
    first_ts: '2026-12-03T23:31:00.000Z',
    last_ts: '2026-12-03T23:31:01.000Z',
    dst_ports: [80],
    peers: 1,
    flow_ids: [],
    sample_flows: [],
    ...overrides,
  };
}

describe('Alerts.target (role origen)', () => {
  const component = new Alerts();

  it('devuelve alert.target cuando viene en la alerta', () => {
    const fuerzaBruta = component.alerts.find(a => a.label === 'FuerzaBruta')!;
    expect(fuerzaBruta.target).toBe('192.168.50.1');
    expect(component.target(fuerzaBruta)).toBe('192.168.50.1');
  });

  it('devuelve el dst_ip común cuando todos los flujos de la alerta van al mismo destino', () => {
    const portScan = component.alerts.find(a => a.label === 'PortScan')!;
    expect(portScan.target).toBeUndefined();
    expect(component.target(portScan)).toBe('192.168.50.52');
  });

  it('devuelve "1 destino" con peers 1 y sin flujos', () => {
    expect(component.target(alert({ peers: 1, sample_flows: [] }))).toBe('1 destino');
  });

  it('devuelve "N destinos" con peers > 1 y flujos a destinos distintos', () => {
    const a = alert({
      peers: 3,
      sample_flows: [flow('f1', '192.168.50.10'), flow('f2', '192.168.50.11'), flow('f3', '192.168.50.12')],
    });
    expect(component.target(a)).toBe('3 destinos');
  });

  it('devuelve "N destinos" con peers > 1 aunque los flujos de muestra compartan un dst_ip', () => {
    const a = alert({
      peers: 3,
      sample_flows: [flow('f1', '192.168.50.10'), flow('f2', '192.168.50.10'), flow('f3', '192.168.50.10')],
    });
    expect(component.target(a)).toBe('3 destinos');
  });
});
