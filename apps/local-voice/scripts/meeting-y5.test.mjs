// Offline-Anschlusspruefungen mit Gegenproben; Verhalten im Browser: meeting-y5.spec.ts.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (file) =>
  readFileSync(
    new URL(`../src/components/settings/meetings/${file}`, import.meta.url),
    "utf8",
  );
const recorder = read("RecorderCard.tsx");
const detail = read("MeetingDetail.tsx");

function contract(name, source, check, before, after = "") {
  test(name, () => {
    check(source);
    assert.ok(
      source.includes(before),
      "Gegenprobe muss den Anschluss entfernen",
    );
    assert.throws(
      () => check(source.replace(before, after)),
      "Ohne Behebung muss die Pruefung rot sein",
    );
  });
}

contract(
  "Kapsel ist nur im aktiven Aufnahmezweig eingehängt",
  recorder,
  (source) => {
    assert.ok(
      /!active \? \([\s\S]*?data-testid="rec-start"[\s\S]*?: \(\s*<RecordingCapsule>/.test(
        source,
      ),
    );
    assert.ok(
      /data-testid="rec-live"[\s\S]*?data-state=\{paused \? "paused" : "recording"\}/.test(
        source,
      ),
    );
  },
  "          <RecordingCapsule>",
);

contract(
  "Kapsel liegt im stabilen Dock und nimmt an dessen Hoehenmessung teil",
  read("RecWorkspace.tsx"),
  (source) => {
    assert.ok(source.includes("capsuleSlot.host(el)"));
    assert.ok(source.includes("value={capsuleSlot.el}"));
    assert.ok(source.includes("observer.observe(dockHost)"));
  },
  "      capsuleSlot.host(el);",
);

contract(
  "Warnhinweis an der Kapsel fuehrt zum Hinweisbereich vor dem Blatt",
  recorder,
  (source) => {
    assert.ok(
      /warningCount > 0[\s\S]*?data-testid="rec-warning-link"[\s\S]*?noticesRef.current\?\.focus/.test(
        source,
      ),
    );
    assert.ok(source.includes('data-testid="recording-notices"'));
  },
  'data-testid="rec-warning-link"',
);

contract(
  "Ausfallereignisse einer fremden Aufnahme veraendern die Kapsel nicht",
  recorder,
  (source) => {
    assert.ok(
      /payload.kind === "health"\) \{\s*if \(payload.meeting_id !== recordingIdRef.current\) return;/.test(
        source,
      ),
    );
  },
  "        if (payload.meeting_id !== recordingIdRef.current) return;",
);

contract(
  "Kapselmenue nutzt die vorhandenen Einstellungen und benennt die Mikrofon-Grenze",
  read("RecordingOptions.tsx"),
  (source) => {
    assert.ok(
      /updateSetting\(\s*"selected_microphone",\s*device.name\s*\)/.test(
        source,
      ),
    );
    assert.ok(/updateSetting\(\s*"meeting_auto_enhance",/.test(source));
    assert.ok(source.includes('t("meetings.capsule.nextMicrophone")'));
    assert.ok(source.includes("<ActionMenu"));
  },
  '"selected_microphone",',
  '"selected_output_device",',
);

const followHandler = detail.match(
  /const toLiveEnd = \(\) => \{([\s\S]*?)\n  \};/,
)?.[1];
assert.ok(followHandler, "Zum-Neuesten-Handler fehlt");
const checkFollow = (body) => {
  const changes = [];
  const element = { scrollTop: 0, scrollHeight: 420 };
  Function(
    "setAutoScrollPref",
    "setFollowing",
    "transcriptRef",
    body,
  )(
    (value) => changes.push(["preference", value]),
    (value) => changes.push(["following", value]),
    { current: element },
  );
  assert.deepEqual(changes, [
    ["preference", "on"],
    ["following", true],
  ]);
  assert.equal(element.scrollTop, 420);
};
contract(
  "Zum Neuesten aktiviert Mitscrollen auch nach ausgeschaltetem Schalter",
  followHandler,
  checkFollow,
  '    setAutoScrollPref("on");',
);

const provisional = detail.match(
  /data-testid=\{(.*?) \? "live-provisional" : undefined\}/,
)?.[1];
assert.ok(provisional, "Vorlaeufig-Markierung fehlt");
const checkProvisional = (expression) => {
  const isProvisional = Function(
    "live",
    "segment",
    "segments",
    `return ${expression};`,
  );
  const segments = [{ segment_index: 0 }, { segment_index: 1 }];
  assert.equal(isProvisional(true, segments[0], segments), false);
  assert.equal(isProvisional(true, segments[1], segments), true);
  assert.equal(isProvisional(false, segments[1], segments), false);
};
contract(
  "Nur die letzte Zeile einer laufenden Aufnahme ist vorlaeufig",
  provisional,
  checkProvisional,
  "live && ",
);

const notesSpec = readFileSync(
  new URL("../tests/meeting-notes.spec.ts", import.meta.url),
  "utf8",
);
const y5Spec = readFileSync(
  new URL("../tests/meeting-y5.spec.ts", import.meta.url),
  "utf8",
);
const headerSpec = readFileSync(
  new URL("../tests/meeting-header.spec.ts", import.meta.url),
  "utf8",
);
// Die Funktion ist seit dem Hotfix standardmaessig aus. Diese Faelle
// pruefen bewusst den eingeschalteten Hinweis, nicht die einfache Kopierzeile.
for (const [name, source, start, end] of [
  ["Y5 (1440 und 390)", y5Spec, "const installY5 =", "const openLive ="],
  ["Startdialog", headerSpec, '  test("Startdialog: Titel,', '  test("Startdialog: Abbrechen'],
  ["Laufende Aufnahme", headerSpec, '  test("laufende Aufnahme: Zeile', '  test("laufende Aufnahme: Pegel'],
]) {
  const setup = source.slice(source.indexOf(start), source.indexOf(end));
  contract(
    `${name}: Hinweis wird vor der Navigation eingeschaltet`,
    setup,
    (body) => {
      const init = body.match(/await page\.addInitScript\(\(\) => \{(\s*\(window as any\)\.__settings\.meeting_notice = \{ enabled: (?:true|false) \};\s*)\}\);/);
      assert.ok(init, "Hinweis braucht eine eigene Initialisierung");
      const window = { __settings: {} };
      Function("window", init[1].replace("(window as any)", "window"))(window);
      assert.equal(window.__settings.meeting_notice.enabled, true);
      const navigation = body.indexOf("await openRecordings(");
      if (navigation >= 0) {
        assert.ok(body.indexOf("__settings.meeting_notice") < navigation);
      }
    },
    "meeting_notice = { enabled: true }",
    "meeting_notice = { enabled: false }",
  );
}
contract(
  "Hinweistests schalten die Funktion vor dem Seitenaufruf ein",
  notesSpec,
  (source) => {
    const helper = source.slice(source.indexOf("const withNotice ="), source.indexOf("const NOTICE_TEXT ="));
    assert.match(helper, /meeting_notice = \{\s*enabled: true,/);
    assert.match(source, /test\.describe\("Hinweis an Teilnehmende", \(\) => \{[^]{0,200}?test\.beforeEach\(async \(\{ page \}\) => \{\s*await withNotice\(page, \{\}\);/);
  },
  "await withNotice(page, {});",
  "await withNotice(page, { enabled: false });",
);
contract(
  "Hinweistests oeffnen den Knopf innerhalb der laufenden Kapsel",
  notesSpec,
  (source) => {
    assert.equal(
      source.split('page.getByTestId("rec-live").getByTestId("recording-notice-open").click()').length - 1,
      1,
    );
  },
  'page.getByTestId("rec-live").getByTestId("recording-notice-open").click()',
  'page.getByTestId("rec-content").getByTestId("recording-notice-open").click()',
);
contract(
  "Blatttests importieren den Ereignishelfer fuer Pause und Aufnahmeende",
  readFileSync(new URL("../tests/meeting-one-sheet.spec.ts", import.meta.url), "utf8"),
  (source) => {
    assert.match(source, /import \{[^}]*\bemitMeeting\b[^}]*\} from "\.\/recLayoutMock"/);
    assert.match(source, /for \(const enabled of \[true, false\]\)/);
    assert.match(source, /__settings.meeting_notice = \{ enabled \}/);
  },
  "calls, emitMeeting, installRecMock",
  "calls, installRecMock",
);
