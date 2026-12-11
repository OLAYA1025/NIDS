import { HttpClient } from '@angular/common/http';
import { Injectable, inject } from '@angular/core';
import { Observable } from 'rxjs';
import { Page, toParams } from './alerts-api';
import { Bounds } from './time-range';

// Las formas de `/api/docs`. Las horas van en ISO 8601, UTC.

export interface Overview {
  from: string;
  to: string;
  /** Sin mirar, sean de cuando sean. */
  new_alerts: number;
  /** Alertas del rango, sin las falsas alarmas. */
  attacks: number;
  traffic: { up_bytes: number; down_bytes: number; total_bytes: number };
  active_devices: number;
}

export interface Interval {
  ts: string;
  up_bytes: number;
  down_bytes: number;
  up_packets: number;
  down_packets: number;
  peak: boolean;
}

export interface Series {
  step: 'minute' | 'hour';
  /** Todos los intervalos del rango, también los que no tienen tráfico. */
  items: Interval[];
}

export interface Conversation {
  /** Quien inicia la conexión. */
  src_ip: string;
  dst_ip: string;
  src2dst_bytes: number;
  dst2src_bytes: number;
  total_bytes: number;
  flows: number;
  duration_ms: number;
}

interface DestinationTraffic {
  ips: number;
  up_bytes: number;
  down_bytes: number;
  total_bytes: number;
}

/** `code` y `name` son `null` si no se conoce el país. */
export interface CountryTraffic extends DestinationTraffic {
  code: string | null;
  name: string | null;
}

/** `asn` es `null` si no se conoce la red. */
export interface AsnTraffic extends DestinationTraffic {
  asn: number | null;
  organization: string | null;
}

export interface DomainQueries {
  domain: string;
  queries: number;
  devices: number;
  last_ts: string;
}

export interface Device {
  mac: string;
  ip: string;
  /** Lo elige el propio dispositivo: no es de fiar. */
  hostname: string | null;
  vendor: string | null;
  /** MAC inventada por el dispositivo, normalmente por privacidad. */
  random_mac: boolean;
  first_seen: string;
  last_seen: string;
  up_bytes: number;
  down_bytes: number;
  total_bytes: number;
}

/** Lo máximo que da el backend en una página. */
export const MAX_PAGE_SIZE = 500;

@Injectable({ providedIn: 'root' })
export class NetworkApi {
  private readonly http = inject(HttpClient);

  overview(bounds: Bounds): Observable<Overview> {
    return this.http.get<Overview>('/api/v1/overview', { params: toParams({ ...bounds }) });
  }

  series(bounds: Bounds): Observable<Series> {
    return this.http.get<Series>('/api/v1/traffic/series', { params: toParams({ ...bounds }) });
  }

  topConversations(bounds: Bounds, pageSize: number): Observable<Page<Conversation>> {
    return this.page('/traffic/top-conversations', bounds, pageSize);
  }

  countries(bounds: Bounds): Observable<Page<CountryTraffic>> {
    return this.page('/destinations/countries', bounds);
  }

  asns(bounds: Bounds): Observable<Page<AsnTraffic>> {
    return this.page('/destinations/asns', bounds);
  }

  domains(bounds: Bounds): Observable<Page<DomainQueries>> {
    return this.page('/destinations/domains', bounds);
  }

  /** Todos, sean de cuando sean. */
  devices(): Observable<Page<Device>> {
    return this.page('/devices');
  }

  deviceAlerts(mac: string, bounds: Bounds): Observable<Page<unknown>> {
    return this.page(`/devices/${mac}/alerts`, bounds, 1);
  }

  private page<T>(path: string, bounds?: Bounds, pageSize = MAX_PAGE_SIZE): Observable<Page<T>> {
    const params = toParams({ ...bounds, page_size: pageSize });
    return this.http.get<Page<T>>(`/api/v1${path}`, { params });
  }
}
