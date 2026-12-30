// Attrappe für @tauri-apps/api/event: `listen` sammelt die Hörer, der Test sendet sie an; `emit` steht unter den Aufrufen.
interface Tauri {
  calls: { cmd: string; args: unknown }[];
  listeners: ((e: { payload: unknown }) => void)[];
}
export async function listen(
  _name: string,
  cb: (e: { payload: unknown }) => void,
): Promise<() => void> {
  const t = (globalThis as unknown as { __tauri: Tauri }).__tauri;
  t.listeners.push(cb);
  return () => undefined;
}
export async function emit(name: string, payload?: unknown): Promise<void> {
  const t = (globalThis as unknown as { __tauri: Tauri }).__tauri;
  t.calls.push({ cmd: `emit:${name}`, args: payload });
}
