import fs from "fs";
import path from "path";
import { fileURLToPath } from "url";
import { parseUniqueJson } from "./check-json-keys";

const __dirname = path.dirname(fileURLToPath(import.meta.url));

// Configuration. Without an argument the app; a directory with languages.json and locales/
// for the tests.
const I18N_DIR = process.argv[2] ?? path.join(__dirname, "..", "src", "i18n");
const LOCALES_DIR = path.join(I18N_DIR, "locales");
const MANIFEST_FILE = path.join(I18N_DIR, "languages.json");
const REFERENCE_LANG = "en";
/** These releases must not be withdrawn silently (lva#1265). Add new releases here. */
const REQUIRED_RELEASES = ["de", "en"];

type TranslationData = Record<string, unknown>;

interface Language {
  code: string;
  released: boolean;
}

interface Leaf {
  path: string[];
  value: unknown;
}

interface ValidationResult {
  missing: string[];
  extra: string[];
  wrong: string[];
}

// Colors for terminal output
const colors: Record<string, string> = {
  reset: "\x1b[0m",
  red: "\x1b[31m",
  green: "\x1b[32m",
  yellow: "\x1b[33m",
  blue: "\x1b[34m",
};

function colorize(text: string, color: string): string {
  return `${colors[color]}${text}${colors.reset}`;
}

const errors: string[] = [];

function fail(message: string): void {
  errors.push(message);
  console.error(colorize(`✗ ${message}`, "red"));
}

function loadJson(file: string, label: string): unknown {
  try {
    const content = fs.readFileSync(file, "utf8");
    return parseUniqueJson(content);
  } catch (error) {
    fail(`Error loading ${label}: ${(error as Error).message}`);
    return null;
  }
}

/** The single source of the interface languages, with its own shape checked. */
function loadManifest(): Language[] {
  const data = loadJson(MANIFEST_FILE, "languages.json");
  if (!Array.isArray(data)) {
    if (data !== null) fail("languages.json: must be a list");
    return [];
  }
  const languages: Language[] = [];
  for (const entry of data as Record<string, unknown>[]) {
    const code = String(entry?.code);
    const text = (value: unknown) =>
      typeof value === "string" && value.trim() !== "";
    const problems = [
      /^[a-z]{2,3}(-[A-Z]{2})?$/.test(code) ? "" : "code",
      text(entry?.name) ? "" : "name",
      text(entry?.nativeName) ? "" : "nativeName",
      entry?.direction === "ltr" || entry?.direction === "rtl"
        ? ""
        : "direction",
      typeof entry?.priority === "number" ? "" : "priority",
      typeof entry?.freigegeben === "boolean" ? "" : "freigegeben",
    ].filter(Boolean);
    if (problems.length > 0)
      fail(`languages.json: ${code} has an invalid ${problems.join(", ")}`);
    if (languages.some((l) => l.code === code))
      fail(`languages.json: ${code} is listed twice`);
    else languages.push({ code, released: entry?.freigegeben === true });
  }
  for (const code of REQUIRED_RELEASES)
    if (!languages.some((l) => l.code === code && l.released))
      fail(`languages.json: ${code} must stay released`);
  return languages;
}

function getDirectories(): string[] {
  return fs
    .readdirSync(LOCALES_DIR, { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name)
    .sort();
}

/** Leaves by key path. Arrays are values (greetings), objects are walked. */
function getLeaves(
  obj: TranslationData,
  prefix: string[] = [],
  leaves = new Map<string, Leaf>(),
): Map<string, Leaf> {
  for (const [key, value] of Object.entries(obj)) {
    const keyPath = prefix.concat([key]);
    if (typeof value === "object" && value !== null && !Array.isArray(value))
      getLeaves(value as TranslationData, keyPath, leaves);
    else leaves.set(JSON.stringify(keyPath), { path: keyPath, value });
  }
  return leaves;
}

const PLURAL_SUFFIX = /_(zero|one|two|few|many|other)$/;

const sibling = (keyPath: string[], name: string) =>
  JSON.stringify(keyPath.slice(0, -1).concat([name]));

/** `base_one` next to `base_other` marks a plural key; single `_one`/`_many` keys are not. */
function pluralBase(
  reference: Map<string, Leaf>,
  keyPath: string[],
): string | null {
  const name = keyPath[keyPath.length - 1];
  const base = name.replace(PLURAL_SUFFIX, "");
  if (base === name) return null;
  const isPlural =
    reference.has(sibling(keyPath, `${base}_one`)) &&
    reference.has(sibling(keyPath, `${base}_other`));
  return isPlural ? base : null;
}

interface Expected {
  /** Key path -> reference leaf it has to match. */
  required: Map<string, Leaf & { plural: boolean }>;
  /** Allowed, but not required. */
  optional: Map<string, Leaf & { plural: boolean }>;
}

/** The keys a language needs: those of the reference, plurals by its own plural rules. */
function expectedKeys(reference: Map<string, Leaf>, lang: string): Expected {
  const expected: Expected = { required: new Map(), optional: new Map() };
  const categories = new Intl.PluralRules(lang).resolvedOptions()
    .pluralCategories as string[];
  for (const [key, leaf] of reference) {
    const base = pluralBase(reference, leaf.path);
    if (base === null) {
      expected.required.set(key, { ...leaf, plural: false });
      continue;
    }
    const parent = leaf.path.slice(0, -1);
    const other = reference.get(sibling(leaf.path, `${base}_other`)) as Leaf;
    // i18next reads `_zero` for a count of 0 in every language.
    for (const category of new Set([...categories, "zero"])) {
      const keyPath = parent.concat([`${base}_${category}`]);
      const id = JSON.stringify(keyPath);
      const template = reference.get(id);
      const needed =
        category !== "zero" || categories.includes(category) || !!template;
      (needed ? expected.required : expected.optional).set(id, {
        path: keyPath,
        value: (template ?? other).value,
        plural: true,
      });
    }
  }
  return expected;
}

const kindOf = (value: unknown) =>
  Array.isArray(value) ? "array" : value === null ? "null" : typeof value;

/** Names of the `{{x}}` placeholders; a plural form may spell out the count. */
function placeholders(text: string, plural: boolean): string {
  const names = [...text.matchAll(/\{\{-?([^{}]*)\}\}/g)]
    .map((match) => match[1].split(",")[0].trim())
    .filter((name) => !plural || name !== "count");
  return [...new Set(names)].sort().join(", ");
}

function compareValue(
  expected: unknown,
  actual: unknown,
  plural: boolean,
): string | null {
  if (kindOf(expected) !== kindOf(actual))
    return `wrong type (${kindOf(actual)} instead of ${kindOf(expected)})`;
  if (Array.isArray(expected)) {
    const items = actual as unknown[];
    if (items.length !== expected.length)
      return `${items.length} items instead of ${expected.length}`;
    for (let i = 0; i < expected.length; i++) {
      const problem = compareValue(expected[i], items[i], plural);
      if (problem) return `item ${i + 1}: ${problem}`;
    }
  }
  if (typeof expected !== "string") return null;
  const text = actual as string;
  if (expected.trim() !== "" && text.trim() === "") return "empty text";
  const wanted = placeholders(expected, plural);
  const found = placeholders(text, plural);
  if (wanted !== found)
    return `placeholder mismatch ({{${found}}} instead of {{${wanted}}})`;
  return null;
}

function compareLanguage(
  reference: Map<string, Leaf>,
  data: TranslationData,
  lang: string,
): ValidationResult {
  const { required, optional } = expectedKeys(reference, lang);
  const actual = getLeaves(data);
  const result: ValidationResult = { missing: [], extra: [], wrong: [] };
  for (const [key, leaf] of required)
    if (!actual.has(key)) result.missing.push(leaf.path.join("."));
  for (const [key, leaf] of actual) {
    const template = required.get(key) ?? optional.get(key);
    if (!template) {
      result.extra.push(leaf.path.join("."));
      continue;
    }
    const problem = compareValue(template.value, leaf.value, template.plural);
    if (problem) result.wrong.push(`${leaf.path.join(".")}: ${problem}`);
  }
  return result;
}

function printList(title: string, entries: string[]): void {
  if (entries.length === 0) return;
  console.log(colorize(`  ${title}:`, "yellow"));
  entries.slice(0, 10).forEach((entry) => console.log(`    - ${entry}`));
  if (entries.length > 10)
    console.log(colorize(`    ... and ${entries.length - 10} more`, "yellow"));
}

function validateTranslations(): void {
  console.log(colorize("\n🌍 Translation Consistency Check\n", "blue"));

  const languages = loadManifest();
  const directories = getDirectories();
  for (const dir of directories)
    if (!languages.some((l) => l.code === dir))
      fail(`locales/${dir} is not listed in languages.json`);
  for (const { code } of languages)
    if (!directories.includes(code))
      fail(`languages.json: ${code} has no directory locales/${code}`);

  // Every file is bundled by the app, so every file has to be readable.
  const data = new Map<string, TranslationData>();
  for (const dir of directories) {
    const loaded = loadJson(
      path.join(LOCALES_DIR, dir, "translation.json"),
      `${dir}/translation.json`,
    );
    if (loaded !== null) data.set(dir, loaded as TranslationData);
  }

  const referenceData = data.get(REFERENCE_LANG);
  if (!referenceData) {
    fail(`Failed to load reference file (${REFERENCE_LANG})`);
    process.exit(1);
  }
  const reference = getLeaves(referenceData);
  console.log(`Reference (${REFERENCE_LANG}) has ${reference.size} keys\n`);

  console.log(colorize("Released languages:", "blue"));
  console.log("─".repeat(60));
  const released = languages.filter(
    (l) => l.released && l.code !== REFERENCE_LANG,
  );
  let passed = 0;
  for (const { code } of released) {
    const langData = data.get(code);
    if (!langData) {
      fail(`${code.toUpperCase()}: no readable translation.json`);
      continue;
    }
    const result = compareLanguage(reference, langData, code);
    const count =
      result.missing.length + result.extra.length + result.wrong.length;
    if (count === 0) {
      passed++;
      console.log(
        colorize(`✓ ${code.toUpperCase()}: All keys present`, "green"),
      );
      continue;
    }
    fail(`${code.toUpperCase()}: Issues found`);
    printList(`Missing ${result.missing.length} keys`, result.missing);
    printList(
      `Extra ${result.extra.length} keys (not in reference)`,
      result.extra,
    );
    printList(`Wrong ${result.wrong.length} values`, result.wrong);
    console.log("");
  }
  console.log("─".repeat(60));

  const unreleased = languages.filter((l) => !l.released && data.has(l.code));
  if (unreleased.length > 0) {
    console.log(
      colorize("\nNot released (not checked for completeness):", "blue"),
    );
    for (const { code } of unreleased) {
      const result = compareLanguage(
        reference,
        data.get(code) as TranslationData,
        code,
      );
      console.log(
        `  ${code}: ${result.missing.length} missing, ${result.extra.length} extra, ${result.wrong.length} wrong`,
      );
    }
  }

  if (errors.length > 0) {
    console.log(
      colorize(
        `\n✗ Validation failed: ${passed}/${released.length} released languages passed besides ${REFERENCE_LANG}, ${errors.length} errors`,
        "red",
      ),
    );
    process.exit(1);
  }
  console.log(
    colorize(
      `\n✓ All ${released.length + 1} released languages have complete translations!`,
      "green",
    ),
  );
  process.exit(0);
}

// Run validation
validateTranslations();
