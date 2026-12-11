import { TestBed } from '@angular/core/testing';
import { Subject, throwError } from 'rxjs';
import { RangeData, rangeData } from './range-data';
import { Bounds, TimeRange } from './time-range';

describe('rangeData', () => {
  let asked: { bounds: Bounds; answer: Subject<string> }[];
  let source: RangeData<string>;
  let fail: boolean;
  const refresh = new Subject<void>();
  const hours = ({ from, to }: Bounds) => (Date.parse(to) - Date.parse(from)) / 3_600_000;

  beforeEach(() => {
    vi.useFakeTimers();
    asked = [];
    fail = false;
    TestBed.runInInjectionContext(() => {
      source = rangeData((bounds) => {
        if (fail) return throwError(() => new Error('sin conexión'));
        const answer = new Subject<string>();
        asked.push({ bounds, answer });
        return answer;
      }, refresh);
    });
    tick();
  });

  afterEach(() => vi.useRealTimers());

  const tick = (ms = 0) => {
    TestBed.tick();
    vi.advanceTimersByTime(ms);
  };
  const choose = (range: '1h' | '7d') => {
    TestBed.inject(TimeRange).selected.set(range);
    tick();
  };

  it('asks for the last 24 hours to begin with', () => {
    expect(hours(asked[0].bounds)).toBe(24);
    expect(source.data()).toBeNull();
    asked[0].answer.next('hoy');
    expect(source.data()).toBe('hoy');
    expect(source.stale()).toBe(false);
  });

  it('keeps the old data, marked as stale, until the new range arrives', () => {
    asked[0].answer.next('hoy');
    choose('7d');
    expect(hours(asked[1].bounds)).toBe(24 * 7);
    expect([source.data(), source.stale()]).toEqual(['hoy', true]);
    asked[1].answer.next('semana');
    expect([source.data(), source.stale()]).toEqual(['semana', false]);
  });

  it('ignores a late answer for a range that is no longer chosen', () => {
    choose('1h');
    asked[1].answer.next('hora');
    asked[0].answer.next('hoy');
    expect(source.data()).toBe('hora');
  });

  it('asks again every minute and when told to', () => {
    tick(60_000);
    expect(asked.length).toBe(2);
    refresh.next();
    expect(asked.length).toBe(3);
  });

  it('keeps the data after a failure and recovers on retry', () => {
    asked[0].answer.next('hoy');
    fail = true;
    source.retry();
    expect([source.data(), source.failed()]).toEqual(['hoy', true]);
    fail = false;
    source.retry();
    asked[1].answer.next('otra vez');
    expect([source.data(), source.failed()]).toEqual(['otra vez', false]);
  });
});
