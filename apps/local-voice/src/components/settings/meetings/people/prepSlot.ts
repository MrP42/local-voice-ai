import { createContext } from "react";

/**
 * Der Platz am unteren Rand der Notizflaeche, an dem die Vorbereitungskarte
 * schwebt (#499, #505). Ohne Platz (null) rendert PrepCard im Fluss.
 */
export const PrepSlotContext = createContext<HTMLElement | null>(null);
