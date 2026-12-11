import { TestBed } from '@angular/core/testing';
import { of } from 'rxjs';
import { Alert, AlertsApi } from './alerts-api';
import { LiveAlerts } from './live-alerts';

class FakeEventSource extends EventTarget {
  static readonly CLOSED = 2;
  static opened: FakeEventSource[] = [];
  readyState = 1;
  onopen?: () => void;
  onerror?: () => void;

  constructor(readonly url: string) {
    super();
    FakeEventSource.opened.push(this);
  }

  close(): void {
    this.readyState = FakeEventSource.CLOSED;
  }
}

describe('LiveAlerts', () => {
  const api = { count: vi.fn() };
  let live: LiveAlerts;
  let changes: (Alert | null)[];

  const last = () => FakeEventSource.opened.at(-1)!;

  beforeEach(() => {
    vi.useFakeTimers();
    vi.stubGlobal('EventSource', FakeEventSource);
    FakeEventSource.opened = [];
    api.count.mockReset().mockReturnValue(of(3));
    TestBed.configureTestingModule({ providers: [{ provide: AlertsApi, useValue: api }] });
    live = TestBed.inject(LiveAlerts);
    changes = [];
    live.changes.subscribe((change) => changes.push(change));
    live.start();
  });

  afterEach(() => {
    live.stop();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('asks for everything again each time it connects', () => {
    expect(last().url).toBe('/api/v1/stream');
    last().onopen!();
    vi.advanceTimersByTime(1000);
    expect(live.connected()).toBe(true);
    expect(changes).toEqual([null]);
    expect(api.count).toHaveBeenCalledWith({ status: 'nueva' });
    expect(live.newCount()).toBe(3);
  });

  it.each(['alert.created', 'alert.updated'])('passes on %s', (name) => {
    last().dispatchEvent(new MessageEvent(name, { data: '{"alert_id":"a1"}' }));
    expect(changes).toEqual([{ alert_id: 'a1' }]);
  });

  it('counts without waiting for the connection', () => {
    vi.advanceTimersByTime(1000);
    expect(live.newCount()).toBe(3);
  });

  it('counts once for many notices in a row', () => {
    for (let i = 0; i < 20; i++) {
      last().dispatchEvent(new MessageEvent('alert.created', { data: '{}' }));
    }
    vi.advanceTimersByTime(1000);
    expect(api.count).toHaveBeenCalledTimes(1);
  });

  it('connects again when the browser gives up', () => {
    last().onopen!();
    last().close();
    last().onerror!();
    expect(live.connected()).toBe(false);
    vi.advanceTimersByTime(5000);
    expect(FakeEventSource.opened.length).toBe(2);
  });

  it('lets the browser retry by itself after a short cut', () => {
    last().readyState = 0;
    last().onerror!();
    vi.advanceTimersByTime(10000);
    expect(FakeEventSource.opened.length).toBe(1);
  });

  it('stays closed after stopping', () => {
    last().close();
    last().onerror!();
    live.stop();
    vi.advanceTimersByTime(10000);
    expect(FakeEventSource.opened.length).toBe(1);
    expect(live.newCount()).toBeNull();
  });
});
