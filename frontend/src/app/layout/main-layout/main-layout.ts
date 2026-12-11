import { Component } from '@angular/core';
import { RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';

@Component({
  selector: 'app-main-layout',
  standalone: true,
  imports: [RouterLink, RouterLinkActive, RouterOutlet],
  templateUrl: './main-layout.html',
  styleUrl: './main-layout.scss',
})
export class MainLayout {
  menuOpen = false;
  selectedRange = '24h';

  closeMenu(): void {
    this.menuOpen = false;
  }

  onRangeChange(event: Event): void {
    this.selectedRange = (event.target as HTMLSelectElement).value;
  }
}
