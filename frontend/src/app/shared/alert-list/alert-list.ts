import { DatePipe, PercentPipe } from '@angular/common';
import { Component, input } from '@angular/core';
import { attackerOf, targetOf } from '../../core/alert-text';
import { Alert } from '../../core/alerts-api';

/** Alertas en pocas líneas: clase, atacante → objetivo, hora y confianza. */
@Component({
  selector: 'app-alert-list',
  imports: [DatePipe, PercentPipe],
  template: `
    @for (alert of alerts(); track alert.alert_id) {
      <div class="row">
        <div>
          <strong>{{ alert.label }}</strong>
          <small>
            {{ attacker(alert) }} → {{ target(alert) }} · {{ alert.ts | date: 'd MMM, HH:mm' }}
          </small>
        </div>
        <b>{{ alert.confidence | percent: '1.0-1' }}</b>
      </div>
    } @empty {
      <p>No hay alertas en este periodo.</p>
    }
  `,
  styles: `
    .row {
      display: flex;
      align-items: center;
      gap: 11px;
      padding: 13px 0;
      border-bottom: 1px solid #22334b;
    }
    .row:last-child {
      border: 0;
    }
    .row > div {
      display: grid;
      flex: 1;
      gap: 4px;
    }
    strong,
    small,
    b,
    p {
      font-size: var(--fs-sm);
    }
    small,
    p {
      color: #8192a9;
    }
    b {
      color: #a8b7c9;
    }
    p {
      padding: 12px 0;
    }
  `,
})
export class AlertList {
  readonly alerts = input.required<Alert[]>();
  readonly attacker = attackerOf;
  readonly target = targetOf;
}
