import { Component } from '@angular/core';
import { PagePlaceholder } from '../../shared/components/page-placeholder/page-placeholder';

@Component({
  selector: 'app-overview',
  standalone: true,
  imports: [PagePlaceholder],
  template: '<app-page-placeholder eyebrow="VISTA GENERAL" title="Resumen" description="Indicadores principales de actividad, alertas y estado de la red." icon="overview" [details]="details" />',
})
export class Overview {
  protected readonly details = ["Tarjetas de indicadores", "Serie temporal de tráfico y picos", "Alertas recientes", "Top 5 de hosts"];
}
