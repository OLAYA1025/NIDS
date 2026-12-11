import { Alert } from './alerts-api';

export function attackerOf(alert: Alert): string {
  return alert.role === 'destino' ? 'Varios orígenes' : alert.ip;
}

export function targetOf(alert: Alert): string {
  if (alert.role === 'destino') return alert.ip;
  if (alert.target) return alert.target;
  const { total, ips } = alert.targets;
  if (total === 1) return ips[0] ?? '1 destino';
  return `${total} destinos`;
}
