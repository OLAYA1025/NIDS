import { formatBytes, formatRate } from './format';

describe('format', () => {
  it.each([
    [0, '0 B'],
    [999, '999 B'],
    [1500, '1,5 kB'],
    [999_999, '1 MB'],
    [2_412_000_000, '2,41 GB'],
  ])('writes %d bytes as %s', (bytes, text) => expect(formatBytes(bytes)).toBe(text));

  it('turns bytes into bits per second', () => {
    expect(formatRate(7_500_000, 60)).toBe('1 Mbps');
  });
});
