// Results of a button press show here, over the page, so nothing on the page
// moves when they appear or go away.
export type ToastKind = 'ok' | 'error' | 'info';

export interface Toast {
  id: number;
  kind: ToastKind;
  text: string;
}

export const toasts = $state<Toast[]>([]);

let next = 0;

export function dismiss(id: number) {
  const index = toasts.findIndex((t) => t.id === id);
  if (index >= 0) toasts.splice(index, 1);
}

export function toast(text: string, kind: ToastKind = 'ok') {
  const id = ++next;
  toasts.push({ id, kind, text });
  if (kind !== 'error') setTimeout(() => dismiss(id), 4500);
}
