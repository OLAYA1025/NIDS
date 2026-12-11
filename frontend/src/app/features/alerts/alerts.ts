import { CommonModule, DatePipe, PercentPipe } from '@angular/common';
import { Component, computed, inject, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { FormsModule } from '@angular/forms';
import {
  EMPTY,
  Observable,
  Subject,
  auditTime,
  catchError,
  firstValueFrom,
  forkJoin,
  map,
  switchMap,
} from 'rxjs';
import {
  ALERTS_PER_PAGE,
  Alert,
  AlertEvent,
  AlertFilter,
  AlertLabel,
  AlertStatus,
  AlertsApi,
  DateRange,
  FLOWS_PER_PAGE,
  Flow,
} from '../../core/alerts-api';
import { LiveAlerts } from '../../core/live-alerts';

const STATUS_LABELS: Record<AlertStatus, string> = {
  nueva: 'Nueva',
  revisada: 'Revisada',
  falsa_alarma: 'Falsa alarma',
};

/** El backend da como mucho estos puertos por alerta. */
const MAX_PORTS = 10;

@Component({
  selector: 'app-alerts',
  standalone: true,
  imports: [CommonModule, FormsModule, DatePipe, PercentPipe],
  templateUrl: './alerts.html',
  styleUrl: './alerts.scss',
})
export class Alerts {
  private readonly api = inject(AlertsApi);
  private readonly listRequests = new Subject<void>();
  private readonly summaryRequests = new Subject<void>();
  private readonly detailRequests = new Subject<string>();

  readonly labels: AlertLabel[] = ['PortScan', 'DoS', 'DDoS', 'FuerzaBruta'];
  readonly statuses: { value: AlertStatus | 'todas'; label: string }[] = [
    { value: 'todas', label: 'Todos los estados' },
    { value: 'nueva', label: 'Nueva' },
    { value: 'revisada', label: 'Revisada' },
    { value: 'falsa_alarma', label: 'Falsa alarma' },
  ];

  readonly alerts = signal<Alert[]>([]);
  /** `null` hasta que llega la primera respuesta. */
  readonly total = signal<number | null>(null);
  readonly page = signal(1);
  readonly pages = computed(() => Math.max(1, Math.ceil((this.total() ?? 0) / ALERTS_PER_PAGE)));
  readonly loadFailed = signal(false);
  readonly summary = signal<Record<AlertStatus, number> | null>(null);
  readonly summaryTotal = computed(() => {
    const summary = this.summary();
    return summary && summary.nueva + summary.revisada + summary.falsa_alarma;
  });

  readonly statusFilter = signal<AlertStatus | 'todas'>('todas');
  readonly labelFilter = signal<AlertLabel | 'todas'>('todas');
  readonly ipFilter = signal('');
  readonly fromDate = signal('');
  readonly toDate = signal('');
  readonly ipIncomplete = computed(() => !!this.ipFilter().trim() && !isIp(this.ipFilter().trim()));
  readonly datesReversed = computed(
    () => !!this.fromDate() && !!this.toDate() && this.fromDate() > this.toDate(),
  );

  readonly selected = signal<Alert | null>(null);
  readonly activeTab = signal<'overview' | 'flows' | 'history'>('overview');
  readonly flows = signal<Flow[]>([]);
  readonly flowsTotal = signal<number | null>(null);
  readonly events = signal<AlertEvent[]>([]);
  readonly detailFailed = signal(false);
  readonly note = signal('');
  readonly saving = signal(false);
  readonly saveFailed = signal(false);
  readonly exportMessage = signal('');

  constructor() {
    this.listRequests
      .pipe(
        switchMap(() =>
          this.api.list(this.filter(), this.page()).pipe(
            catchError(() => {
              this.loadFailed.set(true);
              return EMPTY;
            }),
          ),
        ),
        takeUntilDestroyed(),
      )
      .subscribe(({ items, total }) => {
        this.loadFailed.set(false);
        this.total.set(total);
        this.alerts.set(items);
        // Al cambiar de estado las alertas filtradas, la última página puede desaparecer.
        if (this.page() > this.pages()) this.goTo(this.pages());
      });

    this.summaryRequests
      .pipe(
        switchMap(() =>
          forkJoin({
            nueva: this.api.count({ status: 'nueva' }),
            revisada: this.api.count({ status: 'revisada' }),
            falsa_alarma: this.api.count({ status: 'falsa_alarma' }),
          }).pipe(catchError(() => EMPTY)),
        ),
        takeUntilDestroyed(),
      )
      .subscribe((summary) => this.summary.set(summary));

    this.detailRequests
      .pipe(
        switchMap((id) =>
          forkJoin({ flows: this.api.flows(id, 1), events: this.api.events(id) }).pipe(
            catchError(() => {
              this.detailFailed.set(true);
              return EMPTY;
            }),
          ),
        ),
        takeUntilDestroyed(),
      )
      .subscribe(({ flows, events }) => {
        this.detailFailed.set(false);
        this.flows.set(flows.items);
        this.flowsTotal.set(flows.total);
        this.events.set(events.items);
      });

    const changes = inject(LiveAlerts).changes;
    changes.pipe(takeUntilDestroyed()).subscribe((change) => {
      const selected = this.selected();
      if (!selected || (change && change.alert_id !== selected.alert_id)) return;
      if (change) this.selected.set(change);
      this.detailRequests.next(selected.alert_id);
    });
    // Un ataque puede traer muchos avisos seguidos.
    changes.pipe(auditTime(300), takeUntilDestroyed()).subscribe(() => this.reload());

    this.reload();
  }

  reload(): void {
    this.listRequests.next();
    this.summaryRequests.next();
  }

  applyFilters(): void {
    if (this.datesReversed()) return;
    this.goTo(1);
  }

  goTo(page: number): void {
    this.page.set(page);
    this.listRequests.next();
  }

  clearFilters(): void {
    this.statusFilter.set('todas');
    this.labelFilter.set('todas');
    this.ipFilter.set('');
    this.fromDate.set('');
    this.toDate.set('');
    this.applyFilters();
  }

  openAlert(alert: Alert): void {
    this.selected.set(alert);
    this.activeTab.set('overview');
    this.flows.set([]);
    this.flowsTotal.set(null);
    this.events.set([]);
    this.note.set('');
    this.detailFailed.set(false);
    this.saveFailed.set(false);
    this.detailRequests.next(alert.alert_id);
  }

  closeAlert(): void {
    this.selected.set(null);
  }

  async moreFlows(alert: Alert): Promise<void> {
    const page = Math.floor(this.flows().length / FLOWS_PER_PAGE) + 1;
    try {
      const more = await firstValueFrom(this.api.flows(alert.alert_id, page));
      if (this.selected()?.alert_id !== alert.alert_id) return;
      this.flowsTotal.set(more.total);
      this.flows.update((flows) => {
        const known = new Set(flows.map((flow) => flow.flow_id));
        return [...flows, ...more.items.filter((flow) => !known.has(flow.flow_id))];
      });
    } catch {
      this.detailFailed.set(true);
    }
  }

  updateStatus(status: AlertStatus): Promise<void> {
    return this.save((id, note) => this.api.changeStatus(id, status, note));
  }

  async addNote(): Promise<void> {
    if (!this.note().trim()) return;
    await this.save((id, note) => this.api.addNote(id, note).pipe(map(() => null)));
  }

  async exportJsonl(): Promise<void> {
    this.exportMessage.set('');
    if (this.datesReversed()) return;
    const range = this.dateRange();
    try {
      // Antes de descargar, para no bajar un fichero vacío ni un error.
      const counts = await firstValueFrom(
        forkJoin([
          this.api.count({ ...range, status: 'revisada' }),
          this.api.count({ ...range, status: 'falsa_alarma' }),
        ]),
      );
      if (counts[0] + counts[1] === 0) {
        this.exportMessage.set('No hay alertas revisadas ni falsas alarmas en esas fechas.');
        return;
      }
    } catch {
      this.exportMessage.set('No se ha podido exportar. Comprueba que el backend está arrancado.');
      return;
    }
    const link = document.createElement('a');
    link.href = this.api.exportUrl(range);
    link.download = '';
    link.click();
  }

  actor(alert: Alert): string {
    return alert.role === 'destino' ? 'Varios orígenes' : alert.ip;
  }

  target(alert: Alert): string {
    if (alert.role === 'destino') return alert.ip;
    if (alert.target) return alert.target;
    const { total, ips } = alert.targets;
    if (total === 1) return ips[0] ?? '1 destino';
    return `${total} destinos`;
  }

  ports(alert: Alert): string {
    return alert.dst_ports.join(', ') + (alert.dst_ports.length < MAX_PORTS ? '' : '…');
  }

  portCount(alert: Alert): string {
    const count = alert.dst_ports.length;
    return count < MAX_PORTS ? `${count}` : `${MAX_PORTS} o más`;
  }

  statusLabel(status: AlertStatus): string {
    return STATUS_LABELS[status];
  }

  eventLabel(event: AlertEvent): string {
    if (event.kind === 'nota' || !event.to_status) return 'Nota añadida';
    return `Estado: ${STATUS_LABELS[event.to_status].toLowerCase()}`;
  }

  protocol(flow: Flow): string {
    return { 1: 'ICMP', 6: 'TCP', 17: 'UDP' }[flow.protocol] ?? `${flow.protocol}`;
  }

  confidenceClass(value: number): string {
    return value >= 0.9 ? 'high' : value >= 0.75 ? 'medium' : 'low';
  }

  trackAlert(_: number, alert: Alert): string {
    return alert.alert_id;
  }

  /** Guarda un cambio de la alerta abierta; `send` devuelve cómo queda, si cambia. */
  private async save(send: (id: string, note: string) => Observable<Alert | null>): Promise<void> {
    const id = this.selected()?.alert_id;
    if (!id || this.saving()) return;
    this.saving.set(true);
    this.saveFailed.set(false);
    try {
      const updated = await firstValueFrom(send(id, this.note().trim()));
      if (this.selected()?.alert_id === id) {
        if (updated) this.selected.set(updated);
        this.note.set('');
        this.detailRequests.next(id);
      }
      this.reload();
    } catch {
      this.saveFailed.set(true);
    } finally {
      this.saving.set(false);
    }
  }

  private filter(): AlertFilter {
    const [status, label] = [this.statusFilter(), this.labelFilter()];
    const ip = this.ipFilter().trim();
    return {
      status: status === 'todas' ? undefined : status,
      label: label === 'todas' ? undefined : label,
      ip: isIp(ip) ? ip : undefined,
      ...this.dateRange(),
    };
  }

  /** Los días elegidos, enteros y en hora local. */
  private dateRange(): DateRange {
    return { from: midnight(this.fromDate(), 0), to: midnight(this.toDate(), 1) };
  }
}

function midnight(date: string, daysLater: number): string | undefined {
  if (!date) return undefined;
  const time = new Date(`${date}T00:00:00`);
  time.setDate(time.getDate() + daysLater);
  return time.toISOString();
}

function isIp(text: string): boolean {
  if (text.includes(':')) return /^[\da-f:.]+$/i.test(text) && URL.canParse(`http://[${text}]`);
  const parts = text.split('.');
  return (
    parts.length === 4 && parts.every((part) => /^(0|[1-9]\d{0,2})$/.test(part) && +part <= 255)
  );
}
