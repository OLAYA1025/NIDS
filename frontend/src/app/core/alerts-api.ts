import { HttpClient, HttpParams } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable, map } from 'rxjs';

// Las formas de `/api/docs`. Las horas van en ISO 8601, UTC.

export type AlertStatus = 'nueva' | 'revisada' | 'falsa_alarma';
export type AlertLabel = 'PortScan' | 'DoS' | 'DDoS' | 'FuerzaBruta';

export interface Page<T> {
  items: T[];
  page: number;
  page_size: number;
  total: number;
}

/** Los equipos de un lado del ataque. `total` puede ser mayor que la lista. */
export interface Hosts {
  total: number;
  ips: string[];
}

export interface Alert {
  alert_id: string;
  ts: string;
  label: AlertLabel;
  /** `origen` si `ip` es el atacante, `destino` si es la víctima. */
  role: 'origen' | 'destino';
  ip: string;
  target: string | null;
  flows: number;
  confidence: number;
  first_ts: string;
  last_ts: string;
  /** Como mucho, los 10 más bajos. */
  dst_ports: number[];
  peers: number;
  status: AlertStatus;
  attackers: Hosts;
  targets: Hosts;
}

export interface Flow {
  flow_id: string;
  ts: string;
  src_ip: string;
  src_port: number;
  dst_ip: string;
  dst_port: number;
  protocol: number;
  label: AlertLabel;
  confidence: number;
}

export interface AlertEvent {
  event_id: number;
  ts: string;
  kind: 'cambio_estado' | 'nota';
  username: string;
  from_status: AlertStatus | null;
  to_status: AlertStatus | null;
  note: string | null;
}

export interface DateRange {
  from?: string;
  to?: string;
}

export interface AlertFilter extends DateRange {
  status?: AlertStatus;
  label?: AlertLabel;
  ip?: string;
}

const ALERTS_URL = '/api/v1/alerts';
export const ALERTS_PER_PAGE = 50;
export const FLOWS_PER_PAGE = 100;

@Injectable({ providedIn: 'root' })
export class AlertsApi {
  private readonly http = inject(HttpClient);

  list(filter: AlertFilter, page: number, pageSize = ALERTS_PER_PAGE): Observable<Page<Alert>> {
    const params = toParams({ ...filter, page, page_size: pageSize });
    return this.http.get<Page<Alert>>(ALERTS_URL, { params });
  }

  count(filter: AlertFilter): Observable<number> {
    return this.list(filter, 1, 1).pipe(map((page) => page.total));
  }

  flows(id: string, page: number): Observable<Page<Flow>> {
    const params = toParams({ page, page_size: FLOWS_PER_PAGE });
    return this.http.get<Page<Flow>>(`${ALERTS_URL}/${id}/flows`, { params });
  }

  events(id: string): Observable<Page<AlertEvent>> {
    const params = toParams({ page_size: 500 });
    return this.http.get<Page<AlertEvent>>(`${ALERTS_URL}/${id}/events`, { params });
  }

  changeStatus(id: string, status: AlertStatus, note: string): Observable<Alert> {
    const body = note ? { status, note } : { status };
    return this.http.patch<Alert>(`${ALERTS_URL}/${id}`, body);
  }

  addNote(id: string, note: string): Observable<AlertEvent> {
    return this.http.post<AlertEvent>(`${ALERTS_URL}/${id}/notes`, { note });
  }

  exportUrl({ from, to }: DateRange): string {
    const query = toParams({ from, to }).toString();
    return `${ALERTS_URL}/export${query && `?${query}`}`;
  }
}

export function toParams(values: Record<string, string | number | undefined>): HttpParams {
  const set = Object.entries(values).filter(([, value]) => value !== undefined);
  return new HttpParams({ fromObject: Object.fromEntries(set) as Record<string, string | number> });
}
