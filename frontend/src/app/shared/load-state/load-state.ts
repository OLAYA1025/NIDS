import { Component, input } from '@angular/core';
import { RangeData } from '../../core/range-data';

/** Dice que se está cargando o que no se ha podido; con los datos al día, nada. */
@Component({
  selector: 'app-load-state',
  template: `
    @if (source().failed()) {
      <div class="failed" role="alert">
        <span>
          <strong>No se han podido cargar los datos.</strong> Comprueba que el backend está
          arrancado.
          @if (source().data()) {
            Lo que ves puede no estar al día.
          }
        </span>
        <button type="button" (click)="source().retry()">Reintentar</button>
      </div>
    } @else if (!source().data()) {
      <p class="loading" role="status">Cargando…</p>
    }
  `,
  styles: `
    .failed {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
      margin-bottom: 17px;
      padding: 10px 13px;
      color: #e3bcc0;
      background: #2c1b24;
      border: 1px solid #71383f;
      border-radius: 8px;
      font-size: var(--fs-sm);
      line-height: 1.55;
    }
    strong {
      color: #f7d4d6;
      font-weight: 650;
    }
    button {
      flex: 0 0 auto;
      padding: 7px 11px;
      color: #dceaff;
      background: #17365d;
      border: 1px solid #285386;
      border-radius: 6px;
      font-size: var(--fs-sm);
      cursor: pointer;
    }
    .loading {
      color: var(--text-secondary);
      font-size: var(--fs-md);
    }
  `,
})
export class LoadState {
  readonly source = input.required<RangeData<unknown>>();
}
