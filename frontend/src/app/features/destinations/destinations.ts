import { DatePipe, DecimalPipe, PercentPipe } from '@angular/common';
import { Component, computed, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { forkJoin } from 'rxjs';
import { NetworkApi } from '../../core/network-api';
import { rangeData } from '../../core/range-data';
import { LoadState } from '../../shared/load-state/load-state';

const TOP = 5;

interface Share {
  name: string;
  detail: string;
  /** Parte del volumen total, de 0 a 1. */
  share: number;
}

@Component({
  selector: 'app-destinations',
  standalone: true,
  imports: [DatePipe, DecimalPipe, FormsModule, LoadState, PercentPipe],
  templateUrl: './destinations.html',
  styleUrl: './destinations.scss',
})
export class Destinations {
  private readonly api = inject(NetworkApi);
  readonly source = rangeData((bounds) =>
    forkJoin({
      countries: this.api.countries(bounds),
      asns: this.api.asns(bounds),
      domains: this.api.domains(bounds),
    }),
  );

  readonly countries = computed(() =>
    topShares(this.source.data()?.countries.items ?? [], ({ code, name }) => ({
      name: name ?? code ?? 'País desconocido',
      detail: code ? flag(code) : '🌐',
    })),
  );
  readonly asns = computed(() =>
    topShares(this.source.data()?.asns.items ?? [], ({ asn, organization }) => ({
      name: asn === null ? 'Red desconocida' : `AS${asn}`,
      detail: organization ?? '',
    })),
  );
  readonly knownCountries = computed(
    () => this.source.data()?.countries.items.filter(({ code }) => code !== null).length ?? 0,
  );
  readonly knownAsns = computed(() => {
    const asns = this.source.data()?.asns;
    if (!asns) return 0;
    return asns.total - (asns.items.some(({ asn }) => asn === null) ? 1 : 0);
  });
  /** Cada IP está en un solo país, aunque sea el desconocido. */
  readonly externalIps = computed(
    () => this.source.data()?.countries.items.reduce((sum, { ips }) => sum + ips, 0) ?? 0,
  );

  readonly query = signal('');
  readonly domains = computed(() => {
    const query = this.query().trim().toLowerCase();
    const domains = this.source.data()?.domains.items ?? [];
    return domains.filter(({ domain }) => domain.toLowerCase().includes(query));
  });
}

/** Los que más bytes mueven, y el resto junto. `items` ya viene ordenado. */
function topShares<T extends { total_bytes: number }>(
  items: T[],
  describe: (item: T) => Omit<Share, 'share'>,
): Share[] {
  const sum = (list: T[]) => list.reduce((total, item) => total + item.total_bytes, 0);
  const total = sum(items) || 1;
  const shares = items
    .slice(0, TOP)
    .map((item) => ({ ...describe(item), share: item.total_bytes / total }));
  const rest = items.slice(TOP);
  if (rest.length) shares.push({ name: 'Otros', detail: '', share: sum(rest) / total });
  return shares;
}

/** La bandera de un código de país: sus dos letras, en «indicadores regionales». */
function flag(code: string): string {
  return String.fromCodePoint(...[...code].map((letter) => 0x1f1a5 + letter.charCodeAt(0)));
}
