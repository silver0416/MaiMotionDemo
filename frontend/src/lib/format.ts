/** 時間顯示；支援負的預備時間。 */
export function formatClock(seconds: number): string {
  if (!Number.isFinite(seconds)) return '--:--.---';
  const sign = seconds < 0 ? '-' : '';
  // 先四捨五入到毫秒再拆開，59.9999 秒才會進位成 1:00.000。
  const total = Math.round(Math.abs(seconds) * 1000);
  const [minutes, whole, millis] = [Math.floor(total / 60000), Math.floor(total / 1000) % 60, total % 1000];
  return `${sign}${minutes}:${String(whole).padStart(2, '0')}.${String(millis).padStart(3, '0')}`;
}

export function formatSeconds(seconds: number, digits = 3): string {
  if (!Number.isFinite(seconds)) return '—';
  return `${seconds.toFixed(digits)} 秒`;
}

export function formatNumber(value: number, digits = 3): string {
  if (!Number.isFinite(value)) return '—';
  if (value !== 0 && Math.abs(value) < 0.0005) return value.toExponential(1);
  return value.toFixed(digits);
}

export function formatDelta(value: number, digits = 3): string {
  if (!Number.isFinite(value)) return '—';
  if (Math.abs(value) < 5e-4) return '±0';
  return `${value > 0 ? '+' : ''}${value.toFixed(digits)}`;
}
