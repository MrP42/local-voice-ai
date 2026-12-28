// lva#1265: Das Prüfskript liest die Freigabeliste aus src/i18n/languages.json. Jede Gegenprobe
// verändert eine Kopie von src/i18n und muss rot werden; die unveränderte Kopie ist grün.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  cpSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const app = path.dirname(path.dirname(fileURLToPath(import.meta.url)));

/** Kopie von src/i18n, verändert durch `mutate`; Ergebnis des Prüfskripts. */
function check(mutate = () => {}) {
  const dir = mkdtempSync(path.join(tmpdir(), "lva-i18n-"));
  try {
    cpSync(path.join(app, "src/i18n"), dir, { recursive: true });
    const file = (...parts) => path.join(dir, ...parts);
    const edit = (name, change) => {
      const data = JSON.parse(readFileSync(file(name), "utf8"));
      change(data);
      writeFileSync(file(name), JSON.stringify(data, null, 2));
    };
    mutate({
      file,
      manifest: (change) => edit("languages.json", change),
      locale: (lang, change) =>
        edit(`locales/${lang}/translation.json`, change),
    });
    const run = spawnSync(
      process.execPath,
      ["--import", "tsx", "scripts/check-translations.ts", dir],
      { cwd: app, encoding: "utf8", maxBuffer: 16 * 1024 * 1024 },
    );
    return { status: run.status, output: run.stdout + run.stderr };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const release = (manifest, code, value = true) => {
  manifest.find((l) => l.code === code).freigegeben = value;
};

const red = (result, pattern) => {
  assert.equal(result.status, 1, result.output);
  assert.match(result.output, pattern);
};

test("der Stand im Repository ist grün, unfertige Sprachen werden nur aufgeführt", () => {
  const result = check();
  assert.equal(result.status, 0, result.output);
  assert.match(result.output, /not released/i);
  assert.match(result.output, /\bfr\b.*missing/i);
});

test("fehlende Datei einer freigegebenen Sprache", () => {
  red(
    check(({ file }) => rmSync(file("locales/de/translation.json"))),
    /de\/translation\.json/,
  );
});

test("fehlendes Verzeichnis, auch bei einer nicht freigegebenen Sprache", () => {
  red(
    check(({ file }) => rmSync(file("locales/fr"), { recursive: true })),
    /fr.*no directory/i,
  );
});

test("Verzeichnis ohne Manifesteintrag", () => {
  red(
    check(({ file }) => {
      mkdirSync(file("locales/sk"));
      cpSync(
        file("locales/en/translation.json"),
        file("locales/sk/translation.json"),
      );
    }),
    /sk.*not listed/i,
  );
});

test("kaputtes JSON und doppelter Schlüssel, auch in einer nicht freigegebenen Sprache", () => {
  red(
    check(({ file }) =>
      writeFileSync(file("locales/fr/translation.json"), "{"),
    ),
    /fr\/translation\.json/,
  );
  red(
    check(({ file }) =>
      writeFileSync(file("locales/de/translation.json"), '{"a":1,"a":2}'),
    ),
    /Duplicate JSON key/,
  );
});

test("fehlender Schlüssel", () => {
  red(
    check(({ locale }) => locale("de", (d) => delete d.appLanguage.title)),
    /appLanguage\.title/,
  );
});

test("zusätzlicher Schlüssel", () => {
  red(
    check(({ locale }) => locale("de", (d) => (d.appLanguage.extra = "x"))),
    /appLanguage\.extra/,
  );
});

test("falscher und fehlender Platzhalter", () => {
  red(
    check(({ locale }) =>
      locale("de", (d) => (d.appLanguage.notReleased = "{{sprache}} – x")),
    ),
    /appLanguage\.notReleased.*placeholder/i,
  );
  red(
    check(({ locale }) =>
      locale("de", (d) => (d.appLanguage.notReleased = "ohne")),
    ),
    /appLanguage\.notReleased.*placeholder/i,
  );
});

test("falscher Werttyp, andere Textanzahl und leerer Text", () => {
  red(
    check(({ locale }) => locale("de", (d) => (d.appLanguage.title = 1))),
    /appLanguage\.title.*type/i,
  );
  red(
    check(({ locale }) =>
      locale("de", (d) => d.voiceCall.greeting.morning.pop()),
    ),
    /voiceCall\.greeting\.morning.*items/i,
  );
  red(
    check(({ locale }) => locale("de", (d) => (d.appLanguage.title = " "))),
    /appLanguage\.title.*empty/i,
  );
});

test("eine entzogene Freigabe wird erkannt", () => {
  for (const code of ["de", "en"])
    red(
      check(({ manifest }) => manifest((m) => release(m, code, false))),
      new RegExp(`${code}.*must stay released`, "i"),
    );
});

test("Manifest: doppelter Code und fehlendes Feld", () => {
  red(
    check(({ manifest }) => manifest((m) => m.push({ ...m[0] }))),
    /listed twice/i,
  );
  red(
    check(({ manifest }) => manifest((m) => delete m[1].freigegeben)),
    /freigegeben/,
  );
});

test("eine neu freigegebene unfertige Sprache wird streng geprüft", () => {
  red(
    check(({ manifest }) => manifest((m) => release(m, "fr"))),
    /FR: Issues found/,
  );
});

test("Pluralformen richten sich nach der Sprache", () => {
  // Polnisch braucht one, few, many, other: die englische Kopie allein genügt nicht.
  const polish = (forms) =>
    check(({ file, manifest, locale }) => {
      manifest((m) => release(m, "pl"));
      cpSync(
        file("locales/en/translation.json"),
        file("locales/pl/translation.json"),
      );
      locale("pl", (d) => {
        const walk = (node) => {
          for (const [key, value] of Object.entries(node)) {
            if (typeof value === "object" && !Array.isArray(value)) walk(value);
            else if (key.endsWith("_other") && forms) {
              const base = key.slice(0, -"_other".length);
              if (`${base}_one` in node)
                for (const form of forms) node[`${base}_${form}`] = value;
            }
          }
        };
        walk(d);
      });
    });
  red(polish(null), /_few/);
  const complete = polish(["few", "many"]);
  assert.equal(complete.status, 0, complete.output);
});
