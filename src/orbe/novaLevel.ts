const listeners = new Set<(value: number) => void>();
let current = 0;

export function setNovaLevel(value: number) {
  if (Math.abs(value - current) < 0.01) return;
  current = value;
  listeners.forEach((listener) => listener(value));
}

export function onNovaLevel(listener: (value: number) => void) {
  listeners.add(listener);
  listener(current);
  return () => {
    listeners.delete(listener);
  };
}
