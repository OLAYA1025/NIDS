import { Interval, Series } from '../../core/network-api';
import { bucketsOf, ticksOf } from './buckets';

function series(step: 'minute' | 'hour', start: Date, count: number): Series {
  const ms = step === 'hour' ? 3_600_000 : 60_000;
  const items = Array.from({ length: count }, (_, index): Interval => ({
    ts: new Date(start.getTime() + index * ms).toISOString(),
    up_bytes: 1,
    down_bytes: 10,
    up_packets: 2,
    down_packets: 3,
    peak: false,
  }));
  return { step, items };
}

describe('bucketsOf', () => {
  it('adds up the intervals without losing any', () => {
    const day = series('minute', new Date(2026, 11, 3, 10, 7), 1440);
    const buckets = bucketsOf(day, 32);
    const sum = (pick: (b: (typeof buckets)[0]) => number) =>
      buckets.reduce((total, bucket) => total + pick(bucket), 0);
    expect([sum((b) => b.down), sum((b) => b.up), sum((b) => b.packets)]).toEqual([
      14400, 1440, 7200,
    ]);
  });

  it('cuts at round local hours', () => {
    const buckets = bucketsOf(series('minute', new Date(2026, 11, 3, 10, 7), 1440), 32);
    expect(buckets.length).toBe(25);
    expect(buckets[0].start).toEqual(new Date(2026, 11, 3, 10, 7));
    expect(buckets[0].end).toEqual(new Date(2026, 11, 3, 11, 0));
    expect(buckets[1].start).toEqual(new Date(2026, 11, 3, 11, 0));
  });

  it('cuts a month at local midnights', () => {
    const buckets = bucketsOf(series('hour', new Date(2026, 10, 3, 15), 720), 32);
    expect(buckets[1].start).toEqual(new Date(2026, 10, 4));
    expect(buckets.length).toBe(31);
  });

  it('keeps the peaks the backend marks, with their time', () => {
    const hour = series('minute', new Date(2026, 11, 3, 10), 60);
    hour.items[7].peak = true;
    const peaks = bucketsOf(hour, 12).map((bucket) => bucket.peaks);
    expect(peaks[1]).toEqual([new Date(2026, 11, 3, 10, 7)]);
    expect(peaks.flat().length).toBe(1);
  });
});

describe('ticksOf', () => {
  it.each([
    [0, [4, 3, 2, 1, 0]],
    [730, [800, 600, 400, 200, 0]],
    [1000, [1000, 750, 500, 250, 0]],
  ])('covers %d with round numbers', (max, ticks) => expect(ticksOf(max)).toEqual(ticks));
});
