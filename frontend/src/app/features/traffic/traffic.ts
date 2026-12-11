import { DatePipe, DecimalPipe } from '@angular/common';
import { Component, computed, inject } from '@angular/core';
import { forkJoin } from 'rxjs';
import { BytesPipe, formatRate } from '../../core/format';
import { NetworkApi } from '../../core/network-api';
import { rangeData } from '../../core/range-data';
import { LoadState } from '../../shared/load-state/load-state';
import { stepMs } from '../../shared/traffic-chart/buckets';
import { TopHosts } from '../../shared/top-hosts/top-hosts';
import { TrafficChart } from '../../shared/traffic-chart/traffic-chart';

const CONVERSATIONS = 10;
const HOSTS = 10;

@Component({
  selector: 'app-traffic',
  standalone: true,
  imports: [BytesPipe, DatePipe, DecimalPipe, LoadState, TopHosts, TrafficChart],
  templateUrl: './traffic.html',
  styleUrl: './traffic.scss',
})
export class Traffic {
  private readonly api = inject(NetworkApi);
  readonly source = rangeData((bounds) =>
    forkJoin({
      series: this.api.series(bounds),
      hosts: this.api.topHosts(bounds, HOSTS),
      conversations: this.api.topConversations(bounds, CONVERSATIONS),
    }),
  );

  readonly totals = computed(() => {
    const series = this.source.data()?.series;
    const totals = { bytes: 0, packets: 0, busiest: null as { ts: string; rate: string } | null };
    let most = 0;
    for (const item of series?.items ?? []) {
      const bytes = item.down_bytes + item.up_bytes;
      totals.bytes += bytes;
      totals.packets += item.down_packets + item.up_packets;
      if (bytes > most) {
        most = bytes;
        totals.busiest = { ts: item.ts, rate: formatRate(bytes, stepMs(series!) / 1000) };
      }
    }
    return totals;
  });
}
