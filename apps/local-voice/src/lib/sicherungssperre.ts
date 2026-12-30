let fokus: HTMLElement | null = null;

/**
 * Sperrt die ganze Oberfläche, solange vor dem Ende der App gesichert wird (lva#1367): Eine Eingabe, die erst nach
 * dem Sichern kommt, ginge sonst verloren. Das Feld mit dem Fokus gibt ihn vorher ab und übernimmt so seinen Stand.
 */
export function oberflaecheSperren(): void {
  if (typeof document === "undefined" || document.body.inert) return;
  const aktiv = document.activeElement;
  fokus =
    aktiv instanceof HTMLElement && aktiv !== document.body ? aktiv : null;
  fokus?.blur();
  document.body.inert = true;
}

/** Die App bleibt offen: alles ist wieder bedienbar, der Fokus steht, wo er war. */
export function oberflaecheFreigeben(): void {
  if (typeof document === "undefined" || !document.body.inert) return;
  document.body.inert = false;
  if (fokus?.isConnected && document.activeElement === document.body)
    fokus.focus();
  fokus = null;
}
