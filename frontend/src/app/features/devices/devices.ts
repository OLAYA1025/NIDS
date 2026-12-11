import { Component } from '@angular/core';
import { PagePlaceholder } from '../../shared/components/page-placeholder/page-placeholder';

@Component({
  selector: 'app-devices',
  standalone: true,
  imports: [PagePlaceholder],
  template: '<app-page-placeholder eyebrow="INVENTARIO DE RED" title="Dispositivos" description="Consulta los equipos detectados y revisa su actividad dentro de la red." icon="devices" [details]="details" />',
})
export class Devices {
  protected readonly details = ["Inventario por IP y MAC", "Hostname, fabricante y última actividad", "Tráfico y conversaciones por dispositivo", "Alertas y dominios asociados"];
}
