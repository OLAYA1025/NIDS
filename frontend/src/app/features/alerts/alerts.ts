import { CommonModule, DatePipe, PercentPipe } from '@angular/common';
import { Component } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ALERTS_DEMO } from './data/alerts-demo';

type AlertStatus = 'nueva' | 'revisada' | 'falsa_alarma';
type AlertLabel = 'PortScan' | 'DoS' | 'DDoS' | 'FuerzaBruta';
interface DemoFlow {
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
interface DemoAlert {
  alert_id: string;
  ts: string;
  type: string;
  label: AlertLabel;
  role: 'origen' | 'destino';
  ip: string;
  target?: string;
  flows: number;
  confidence: number;
  first_ts: string;
  last_ts: string;
  dst_ports: number[];
  peers: number;
  flow_ids: string[];
  sample_flows: DemoFlow[];
}
interface AlertEvent { action: string; note?: string; at: string; }

@Component({
  selector: 'app-alerts',
  standalone: true,
  imports: [CommonModule, FormsModule, DatePipe, PercentPipe],
  templateUrl: './alerts.html',
  styleUrl: './alerts.scss',
})
export class Alerts {
  readonly labels: AlertLabel[] = ['PortScan', 'DoS', 'DDoS', 'FuerzaBruta'];
  readonly statuses: { value: AlertStatus | 'todas'; label: string }[] = [
    { value: 'todas', label: 'Todos los estados' },
    { value: 'nueva', label: 'Nueva' },
    { value: 'revisada', label: 'Revisada' },
    { value: 'falsa_alarma', label: 'Falsa alarma' },
  ];
  readonly alerts: DemoAlert[] = ALERTS_DEMO.map((alert) => ({ ...alert, dst_ports: [...alert.dst_ports], flow_ids: [...alert.flow_ids], sample_flows: alert.sample_flows.map((flow) => ({ ...flow })) } as DemoAlert));
  readonly statusById: Record<string, AlertStatus> = Object.fromEntries(this.alerts.map(a => [a.alert_id, 'nueva' as AlertStatus]));
  readonly eventsById: Record<string, AlertEvent[]> = Object.fromEntries(this.alerts.map(a => [a.alert_id, [{ action: 'Alerta recibida por el sistema', at: a.ts }]]));
  selected: DemoAlert | null = null;
  statusFilter: AlertStatus | 'todas' = 'todas';
  labelFilter: AlertLabel | 'todas' = 'todas';
  ipFilter = '';
  fromDate = '';
  toDate = '';
  note = '';
  activeTab: 'overview' | 'flows' | 'history' = 'overview';
  showExportInfo = false;

  get filteredAlerts(): DemoAlert[] {
    const ip = this.ipFilter.trim().toLowerCase();
    return [...this.alerts]
      .filter(a => this.statusFilter === 'todas' || this.statusById[a.alert_id] === this.statusFilter)
      .filter(a => this.labelFilter === 'todas' || a.label === this.labelFilter)
      .filter(a => !ip || a.ip.toLowerCase().includes(ip) || (a.target ?? '').toLowerCase().includes(ip))
      .filter(a => !this.fromDate || new Date(a.ts) >= new Date(`${this.fromDate}T00:00:00`))
      .filter(a => !this.toDate || new Date(a.ts) <= new Date(`${this.toDate}T23:59:59`))
      .sort((a, b) => new Date(b.ts).getTime() - new Date(a.ts).getTime());
  }

  get newCount(): number { return Object.values(this.statusById).filter(s => s === 'nueva').length; }
  get reviewedCount(): number { return Object.values(this.statusById).filter(s => s === 'revisada').length; }
  get falseCount(): number { return Object.values(this.statusById).filter(s => s === 'falsa_alarma').length; }

  openAlert(alert: DemoAlert): void { this.selected = alert; this.note = ''; this.activeTab = 'overview'; }
  closeAlert(): void { this.selected = null; }
  statusOf(alert: DemoAlert): AlertStatus { return this.statusById[alert.alert_id]; }
  actor(alert: DemoAlert): string { return alert.role === 'destino' ? 'Varios orígenes' : alert.ip; }
  target(alert: DemoAlert): string {
    if (alert.role === 'destino') return alert.ip;
    if (alert.target) return alert.target;
    const dstIps = new Set(alert.sample_flows.map(flow => flow.dst_ip));
    if (alert.peers <= 1 && dstIps.size === 1) return [...dstIps][0];
    return alert.peers === 1 ? '1 destino' : `${alert.peers} destinos`;
  }
  ports(alert: DemoAlert): string { return alert.dst_ports.join(', '); }
  confidenceClass(value: number): string { return value >= 0.9 ? 'high' : value >= 0.75 ? 'medium' : 'low'; }

  updateStatus(status: AlertStatus): void {
    if (!this.selected) return;
    const id = this.selected.alert_id;
    this.statusById[id] = status;
    this.eventsById[id].push({ action: status === 'revisada' ? 'Alerta marcada como revisada' : 'Alerta marcada como falsa alarma', at: new Date().toISOString(), note: this.note.trim() || undefined });
    this.note = '';
  }

  addNote(): void {
    if (!this.selected || !this.note.trim()) return;
    this.eventsById[this.selected.alert_id].push({ action: 'Nota añadida', note: this.note.trim(), at: new Date().toISOString() });
    this.note = '';
    this.activeTab = 'history';
  }

  exportJsonl(): void {
    const eligible = this.filteredAlerts.filter(a => ['revisada', 'falsa_alarma'].includes(this.statusById[a.alert_id]));
    if (!eligible.length) { this.showExportInfo = true; return; }
    const lines = eligible.map(a => { const { sample_flows, ...alertData } = a; return JSON.stringify({ ...alertData, status: this.statusById[a.alert_id], related_flows: sample_flows, events: this.eventsById[a.alert_id] }); });
    const blob = new Blob([lines.join('\n') + '\n'], { type: 'application/x-ndjson;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement('a'); anchor.href = url; anchor.download = 'nids-alertas-revisadas-demo.jsonl'; anchor.click(); URL.revokeObjectURL(url);
    this.showExportInfo = false;
  }

  clearFilters(): void { this.statusFilter = 'todas'; this.labelFilter = 'todas'; this.ipFilter = ''; this.fromDate = ''; this.toDate = ''; }
  trackAlert(_: number, alert: DemoAlert): string { return alert.alert_id; }
}
