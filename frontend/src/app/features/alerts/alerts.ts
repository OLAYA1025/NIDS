import { Component } from '@angular/core';
import { PagePlaceholder } from '../../shared/components/page-placeholder/page-placeholder';

@Component({
  selector: 'app-alerts',
  standalone: true,
  imports: [PagePlaceholder],
  template: '<app-page-placeholder eyebrow="CENTRO DE ALERTAS" title="Alertas" description="Consulta, clasifica y revisa las detecciones generadas por el motor NIDS." icon="alerts" [details]="details" />',
})
export class Alerts {
  protected readonly details = ["Listado con filtros por estado, clase, IP y fecha", "Detalle de atacante, objetivo y confianza", "Historial, notas y flujos relacionados", "Exportación de alertas revisadas"];
}
