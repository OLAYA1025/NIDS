import { Pipe, PipeTransform } from '@angular/core';

const number = new Intl.NumberFormat('es', { maximumSignificantDigits: 3 });

/** De mil en mil, como los discos y las tarifas de datos: 1 kB son 1000 bytes. */
function scale(value: number, units: string[]): string {
  let index = 0;
  while (value >= 999.5 && index < units.length - 1) {
    value /= 1000;
    index += 1;
  }
  return `${number.format(value)} ${units[index]}`;
}

export function formatBytes(bytes: number): string {
  return scale(bytes, ['B', 'kB', 'MB', 'GB', 'TB', 'PB']);
}

/** Velocidad media: los bytes repartidos entre los segundos, en bits. */
export function formatRate(bytes: number, seconds: number): string {
  return scale((bytes * 8) / seconds, ['bps', 'kbps', 'Mbps', 'Gbps', 'Tbps']);
}

@Pipe({ name: 'bytes' })
export class BytesPipe implements PipeTransform {
  transform(bytes: number): string {
    return formatBytes(bytes);
  }
}
