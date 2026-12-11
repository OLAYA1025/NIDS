import { Component, computed, input } from '@angular/core';
import { BytesPipe } from '../../core/format';
import { HostTraffic } from '../../core/network-api';

/** Los equipos que más datos mueven, con una barra comparada con el primero. */
@Component({
  selector: 'app-top-hosts',
  imports: [BytesPipe],
  template: `
    @for (host of hosts(); track host.ip) {
      <div class="host">
        <b>{{ host.ip }}</b>
        <strong>{{ host.total_bytes | bytes }}</strong>
        <div class="track"><i [style.width.%]="(host.total_bytes / most()) * 100"></i></div>
        <small
          >{{ host.down_bytes | bytes }} recibidos · {{ host.up_bytes | bytes }} enviados</small
        >
      </div>
    } @empty {
      <p>No hay tráfico en este periodo.</p>
    }
  `,
  styles: `
    .host {
      display: grid;
      grid-template-columns: 1fr auto;
      gap: 7px;
      margin-top: 16px;
      font-size: var(--fs-sm);
    }
    b {
      color: #d7e2f0;
      font-weight: 550;
    }
    strong {
      color: #dce6f3;
    }
    .track {
      grid-column: 1 / -1;
      height: 6px;
      overflow: hidden;
      background: #1e3047;
      border-radius: 9px;
    }
    .track i {
      display: block;
      height: 100%;
      background: #3b82f6;
      border-radius: 9px;
    }
    small {
      grid-column: 1 / -1;
      color: #8192a9;
      font-size: var(--fs-xs);
    }
    p {
      padding: 12px 0;
      color: #8192a9;
      font-size: var(--fs-sm);
    }
  `,
})
export class TopHosts {
  /** Ordenados de más a menos. */
  readonly hosts = input.required<HostTraffic[]>();
  readonly most = computed(() => this.hosts()[0]?.total_bytes || 1);
}
