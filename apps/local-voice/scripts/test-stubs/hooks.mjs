// Lader für scripts/assistent-engine.test.mjs: löst den Alias `@/` auf, ergänzt `.ts` und ersetzt
// Tauri, Audio und Orchestrierung durch Attrappen (die Engine selbst läuft unverändert).
import { existsSync, readFileSync, statSync } from "node:fs";
import * as modul from "node:module";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const HIER = path.dirname(fileURLToPath(import.meta.url));
const SRC = path.resolve(HIER, "../../src");
const stub = (name) => path.join(HIER, name);

const PAKETE = {
  "@tauri-apps/api/core": stub("tauri-core.ts"),
  "@tauri-apps/api/event": stub("tauri-event.ts"),
  "@tauri-apps/api/webviewWindow": stub("leer.ts"),
};

const ERSATZ = new Map([
  [path.join(SRC, "components/voice-call/audio.ts"), stub("audio.ts")],
  [
    path.join(SRC, "components/voice-call/orchestration.ts"),
    stub("orchestration.ts"),
  ],
  [path.join(SRC, "stores/settingsStore.ts"), stub("settingsStore.ts")],
  [path.join(SRC, "stores/complianceStore.ts"), stub("complianceStore.ts")],
  [path.join(SRC, "i18n/index.ts"), stub("i18n.ts")],
  [
    path.join(SRC, "components/settings/meetings/DocUsageLine.tsx"),
    stub("docUsageLine.ts"),
  ],
]);

/** `register(…, { data: { echterTon: true } })`: das echte audio.ts statt der Attrappe (für Tests des Mikrofons). */
export function initialize(data) {
  if (data?.echterTon)
    ERSATZ.delete(path.join(SRC, "components/voice-call/audio.ts"));
}

const ENDUNGEN = ["", ".ts", ".tsx", "/index.ts"];

function datei(basis) {
  // path.normalize: unter Windows mischt `basis + "/index.ts"` sonst Trennzeichen, und der
  // ERSATZ-Abgleich (z. B. i18n mit import.meta.glob) greift nicht.
  return ENDUNGEN.map((e) => path.normalize(basis + e)).find(
    (f) => existsSync(f) && statSync(f).isFile(),
  );
}

export async function resolve(specifier, context, next) {
  // `…orchestration.ts?echt`: die echte Orchestrierung statt der Attrappe (für Tests, die `prepare` selbst prüfen).
  if (specifier.endsWith("?echt") && context.parentURL?.startsWith("file:")) {
    const ohne = specifier.slice(0, -"?echt".length);
    const echt = datei(
      ohne.startsWith("@/")
        ? path.join(SRC, ohne.slice(2))
        : path.resolve(path.dirname(fileURLToPath(context.parentURL)), ohne),
    );
    if (echt)
      return { url: pathToFileURL(echt).href + "?echt", shortCircuit: true };
  }
  if (PAKETE[specifier])
    return { url: pathToFileURL(PAKETE[specifier]).href, shortCircuit: true };
  let basis = null;
  if (specifier.startsWith("@/")) basis = path.join(SRC, specifier.slice(2));
  else if (
    (specifier.startsWith("./") || specifier.startsWith("../")) &&
    context.parentURL?.startsWith("file:")
  )
    basis = path.resolve(
      path.dirname(fileURLToPath(context.parentURL)),
      specifier,
    );
  const gefunden = basis ? datei(basis) : undefined;
  if (!gefunden) return next(specifier, context);
  return {
    url: pathToFileURL(ERSATZ.get(gefunden) ?? gefunden).href,
    shortCircuit: true,
  };
}

// Der Gesprächsspeicher liest `import.meta.env.DEV` (Vite); unter Node gibt es das nicht: im Test gilt „DEV“, damit
// er seine Engine als `window.__voiceCallEngine` herausgibt (wie in der Entwicklung für die Oberflächentests).
export async function load(url, context, next) {
  // Die echte Orchestrierung (`?echt`) hat Parameter-Eigenschaften, die Node nur mit „transform“ versteht
  // (`module.stripTypeScriptTypes`, Node >= 22.13; Tests, die sie brauchen, prüfen das vorher).
  if (url.endsWith("?echt") && typeof modul.stripTypeScriptTypes === "function")
    return {
      format: "module",
      shortCircuit: true,
      source: modul.stripTypeScriptTypes(
        readFileSync(fileURLToPath(url), "utf8"),
        { mode: "transform" },
      ),
    };
  const geladen = await next(url, context);
  if (!url.endsWith("/stores/voiceCallStore.ts") || geladen.source == null)
    return geladen;
  return {
    ...geladen,
    source: String(geladen.source).replaceAll("import.meta.env.DEV", "true"),
  };
}
