import { Component } from '@angular/core';
import { PagePlaceholder } from '../../shared/components/page-placeholder/page-placeholder';

@Component({
  selector: 'app-traffic',
  standalone: true,
  imports: [PagePlaceholder],
  template: '<app-page-placeholder eyebrow="ANÁLISIS DE TRÁFICO" title="Tráfico" description="Explora el volumen de tráfico de la red y las conversaciones entre dispositivos." icon="traffic" [details]="details" />',
})
export class Traffic {
  protected readonly details = ["Series de bytes y paquetes", "Subida, bajada y picos detectados", "Hosts con mayor consumo", "Conversaciones principales"];
}
