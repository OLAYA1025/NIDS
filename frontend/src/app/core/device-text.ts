import { Device } from './network-api';

export function vendorOf(device: Device): string {
  return device.vendor ?? (device.random_mac ? 'MAC aleatoria' : 'Desconocido');
}
