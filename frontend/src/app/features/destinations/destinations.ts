import { Component } from '@angular/core';
import { PagePlaceholder } from '../../shared/components/page-placeholder/page-placeholder';

@Component({
  selector: 'app-destinations',
  standalone: true,
  imports: [PagePlaceholder],
  template: '<app-page-placeholder eyebrow="INTELIGENCIA DE DESTINOS" title="Destinos externos" description="Identifica los países, redes y dominios con los que se comunica la red." icon="destinations" [details]="details" />',
})
export class Destinations {
  protected readonly details = ["Ranking de países", "Ranking de ASN", "Dominios consultados y dispositivos", "Nota sobre visibilidad limitada por DNS cifrado"];
}
